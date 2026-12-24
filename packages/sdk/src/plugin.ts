import { IpcError, type CommandOptions, type IpcClient } from './ipc-client.js';
import type {
  PluginErrorCode,
  PluginKeyKind,
  PluginServiceStatus,
  PluginsResolveArgs,
  PluginsResolveReply,
  PluginState,
} from './ipc-types.js';

// Plugin channels are declared at run time, so the generated channel maps don't list them.
type UntypedClient = {
  subscribe(channel: string, cb: (payload: unknown) => void): () => void;
  command(channel: string, payload: unknown, options?: CommandOptions): Promise<unknown>;
};

const ERROR_CODES: Record<PluginErrorCode, true> = {
  not_found: true,
  denied: true,
  invalid: true,
  unavailable: true,
  timeout: true,
  cancelled: true,
  conflict: true,
  internal: true,
};

/**
 * Why a plugin call failed. `message` holds only the code, so an error nobody catches logs nothing
 * the plugin said; that is in `detail`.
 */
export class PluginError extends Error {
  readonly code: PluginErrorCode;
  /** The plugin's or the host's own text. It can be sensitive. */
  readonly detail: string;

  constructor(code: PluginErrorCode, detail = '') {
    super(`[ipc] plugin call failed: ${code}`);
    this.name = 'PluginError';
    this.code = code;
    this.detail = detail;
  }
}

/** The host puts the plugin protocol's code in front of the message: `conflict: text`. */
function toPluginError(error: unknown): PluginError {
  if (error instanceof PluginError) return error;
  if (!(error instanceof IpcError)) return new PluginError('internal');
  const split = error.detail.indexOf(': ');
  const prefix = error.detail.slice(0, Math.max(split, 0));
  if (Object.hasOwn(ERROR_CODES, prefix)) {
    return new PluginError(prefix as PluginErrorCode, error.detail.slice(split + 2));
  }
  switch (error.code) {
    case 'timeout':
      return new PluginError('timeout');
    case 'disposed':
      return new PluginError('cancelled');
    // Nothing answers this command now. The bus doesn't say whether it is private, not declared
    // or only not running.
    case 'unknown_command':
    case 'unknown_channel':
    case 'handler_not_registered':
    case 'mock':
      return new PluginError('unavailable', error.detail);
    case 'invalid_payload':
    case 'bad_request':
    case 'unsupported_version':
      return new PluginError('invalid', error.detail);
    default:
      return new PluginError('internal', error.detail);
  }
}

const SEGMENT = '[a-z0-9][a-z0-9_-]*';
const ALIAS = new RegExp(`^${SEGMENT}$`);
const CHANNEL_KEY = new RegExp(`^${SEGMENT}(?:\\.${SEGMENT})*$`);

/** Absent becomes `undefined`, which JSON can't produce, so it differs from a value of `null`. */
function unwrap<T>(state: PluginState): T | undefined {
  return state.present ? (state.value as T) : undefined;
}

/**
 * The public side of one plugin, by its alias in the shell config: retained state, transient
 * events and commands. Private keys are refused by the host, not here.
 *
 * It has no way to write state, emit events or handle commands: only the plugin's service does.
 */
export class PluginClient {
  readonly alias: string;
  private readonly _client: IpcClient;
  private readonly _bus: UntypedClient;
  private readonly _stops = new Set<() => void>();
  private readonly _channels = new Map<string, Promise<string>>();

  constructor(client: IpcClient, alias: string) {
    // A dot would reach into another plugin's keys.
    if (!ALIAS.test(alias)) throw new TypeError(`[ipc] invalid plugin alias "${alias}"`);
    this.alias = alias;
    this._client = client;
    this._bus = client as unknown as UntypedClient;
  }

  /**
   * Follow a state key. `cb` gets the current value at once, then every change. `undefined` means
   * the key has no value, for example because the service isn't running: show it as unknown, not as
   * off or empty. The watch goes on across restarts of the service.
   */
  watch<T = unknown>(key: string, cb: (value: T | undefined) => void): () => void {
    return this._listen('state', key, (payload) => cb(unwrap<T>(payload as PluginState)));
  }

  /** A state key as a store that holds the last value. */
  state<T = unknown>(key: string): PluginStore<T> {
    return new PluginStore<T>((cb) => this.watch<T>(key, cb));
  }

  /**
   * Listen to a transient event. Nothing is replayed. If this surface falls too far behind, the
   * oldest events are dropped and `bus.dropped` reports how many.
   */
  on<T = unknown>(event: string, cb: (payload: T) => void): () => void {
    return this._listen('event', event, (payload) => cb(payload as T));
  }

  /** Follow whether the service runs. Independent of its state, which is absent while it doesn't. */
  status(cb: (status: PluginServiceStatus | undefined) => void): () => void {
    return this._track(
      this._bus.subscribe(`bus.service.${this.alias}`, (payload) =>
        cb(unwrap<PluginServiceStatus>(payload as PluginState)),
      ),
    );
  }

  /**
   * Call a command. Rejects with a `PluginError`. A call that times out here may still run, and
   * nothing is retried. The host gives up after 30 seconds, whatever `timeoutMs` is.
   */
  async call<R = unknown>(
    command: string,
    payload: unknown = null,
    options?: CommandOptions,
  ): Promise<R> {
    try {
      const channel = this._direct('command', command) ?? (await this._resolve('command', command));
      return (await this._bus.command(channel, payload, options)) as R;
    } catch (error) {
      throw toPluginError(error);
    }
  }

  /** Stops every watch and listener made here. The surface going away does the same. */
  dispose(): void {
    for (const stop of [...this._stops]) stop();
  }

  private _listen(kind: PluginKeyKind, key: string, cb: (payload: unknown) => void): () => void {
    const direct = this._direct(kind, key);
    if (direct !== undefined) return this._track(this._bus.subscribe(direct, cb));

    let off: (() => void) | undefined;
    let stopped = false;
    if (!this._client.isMock) {
      this._resolve(kind, key)
        .then((channel) => {
          if (!stopped) off = this._bus.subscribe(channel, cb);
        })
        .catch((error: unknown) => {
          // Without the key, which can be sensitive.
          if (!stopped) {
            console.warn(`[ipc] plugin ${kind} subscription refused: ${toPluginError(error).code}`);
          }
        });
    }
    return this._track(() => {
      stopped = true;
      off?.();
    });
  }

  private _track(off: () => void): () => void {
    const stop = () => {
      if (this._stops.delete(stop)) off();
    };
    this._stops.add(stop);
    return stop;
  }

  /** The channel of a key that can be one as it is. */
  private _direct(kind: PluginKeyKind, key: string): string | undefined {
    if (!CHANNEL_KEY.test(key)) return undefined;
    return `${kind === 'event' ? 'ext-event' : 'ext'}.${this.alias}.${key}`;
  }

  /** Asks the host for the channel of any other key, such as one in mixed case. */
  private _resolve(kind: PluginKeyKind, key: string): Promise<string> {
    const id = `${kind}:${key}`;
    let channel = this._channels.get(id);
    if (channel === undefined) {
      const args: PluginsResolveArgs = { plugin: this.alias, kind, key };
      channel = this._bus
        .command('plugins.resolve', args)
        .then((reply) => (reply as PluginsResolveReply).channel);
      this._channels.set(id, channel);
      // The plugin may be added later, so a refusal isn't kept.
      channel.catch(() => this._channels.delete(id));
    }
    return channel;
  }
}

/** The last value of a plugin's state key. */
export class PluginStore<T> {
  private _value: T | undefined;
  private _received = false;
  private readonly _listeners = new Set<(value: T | undefined) => void>();
  private readonly _off: () => void;

  constructor(watch: (cb: (value: T | undefined) => void) => () => void) {
    this._off = watch((value) => {
      this._value = value;
      this._received = true;
      for (const listener of this._listeners) listener(value);
    });
  }

  /** `undefined` while the key has no value or none has arrived yet. */
  get(): T | undefined {
    return this._value;
  }

  /** Fires for every change, and at once if the state is already known, absent included. */
  on(cb: (value: T | undefined) => void): () => void {
    this._listeners.add(cb);
    if (this._received) cb(this._value);
    return () => this._listeners.delete(cb);
  }

  dispose(): void {
    this._off();
    this._listeners.clear();
  }
}

/** The plugin configured under `alias`: `plugin(ipc, 'hello').watch('greeting', ...)`. */
export function plugin(client: IpcClient, alias: string): PluginClient {
  return new PluginClient(client, alias);
}
