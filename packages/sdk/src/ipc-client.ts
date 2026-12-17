import {
  IPC_VERSION,
  type EventChannel,
  type CommandChannel,
  type PayloadOf,
  type ArgsOf,
  type ReplyOf,
  type IpcEnvelope,
  type EventEnvelope,
  type ReplyEnvelope,
  type ErrorEnvelope,
} from './ipc-types.ts';

// --- Prefix subscription types ---

export type PrefixEventChannel = `${string}.*`;

type PrefixBase<P extends PrefixEventChannel> =
  P extends `${infer B}.*` ? B : never;

/** Union of all event payloads whose channel starts with `P`'s base. */
export type PrefixPayloadOf<P extends PrefixEventChannel> =
  PayloadOf<Extract<EventChannel, `${PrefixBase<P>}.${string}`>>;

// --- Transport globals ---

declare global {
  function __busSend(json: string): void;
}

// --- Internal types ---

type InFlight = {
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
};

type SubEntry = { channel: string; cb: (payload: unknown) => void };

const COMMAND_TIMEOUT_MS = 5_000;

let sharedCounter = 0;
const receivers = new Set<(envelope: IpcEnvelope) => void>();

/**
 * Subscriptions per channel over all live clients. The host sees them as one bus client, so a
 * channel is unsubscribed only when no client uses it any more.
 */
const liveSubscriptions = new Map<string, number>();

function wasSentHere(id: string): boolean {
  const match = /^cmd-(\d+)$/.exec(id);
  return match !== null && Number(match[1]) >= 1 && Number(match[1]) <= sharedCounter;
}

function hasTransport(): boolean {
  return typeof globalThis.__busSend === 'function';
}

function channelMatches(subscription: string, channel: string): boolean {
  if (subscription.endsWith('.*')) {
    const prefix = subscription.slice(0, -1); // "hyprland."
    return channel.startsWith(prefix) && channel.length > prefix.length;
  }
  return subscription === channel;
}

/**
 * Inbound entry point called by the Rust host with each envelope JSON string.
 * Dispatches the parsed envelope to every live client.
 */
export function busReceive(json: string): void {
  let envelope: IpcEnvelope;
  try {
    envelope = JSON.parse(json) as IpcEnvelope;
  } catch {
    console.warn('[ipc] failed to parse inbound message:', json);
    return;
  }

  for (const receive of receivers) receive(envelope);
}

// --- IpcClient ---

export class IpcClient {
  private readonly _send: (json: string) => void;
  private readonly _inflight = new Map<string, InFlight>();
  private _subs: SubEntry[] = [];
  private readonly _readyPromise: Promise<void>;
  private _markReady: () => void = () => {};
  private _isMock: boolean;

  private constructor(send: (json: string) => void, isMock: boolean) {
    this._send = send;
    this._isMock = isMock;
    this._readyPromise = new Promise<void>((resolve) => {
      this._markReady = resolve;
    });
  }

  /**
   * Create a live or mock client.
   *
   * In live mode: connects via `globalThis.__busSend`.
   * In mock mode: auto-detected when no transport is present, or forced
   * with `{ mock: true }`. Fixtures are loaded lazily from `./fixtures/index.ts`.
   */
  static create(opts?: { mock?: boolean }): IpcClient {
    const forceMock = opts?.mock ?? false;
    return (!forceMock && hasTransport())
      ? IpcClient._createLive()
      : IpcClient._createMock();
  }

  private static _createLive(): IpcClient {
    const send = (json: string) => globalThis.__busSend(json);
    const client = new IpcClient(send, false);
    receivers.add((envelope) => client._dispatch(envelope));
    client._markReady();
    return client;
  }

  private static _createMock(): IpcClient {
    const client = new IpcClient(() => { /* outbound dropped in mock mode */ }, true);
    client._markReady();
    return client;
  }

  /** Resolves when the transport is live (immediately in mock mode). */
  get ready(): Promise<void> {
    return this._readyPromise;
  }

  get isMock(): boolean {
    return this._isMock;
  }

  // Overloads for exact-channel and prefix subscriptions.
  subscribe<C extends EventChannel>(
    channel: C,
    cb: (payload: PayloadOf<C>) => void,
  ): () => void;
  subscribe<P extends PrefixEventChannel>(
    channel: P,
    cb: (payload: PrefixPayloadOf<P>) => void,
  ): () => void;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  subscribe(channel: string, cb: (payload: any) => void): () => void {
    const entry: SubEntry = { channel, cb };
    this._subs.push(entry);

    if (this._isMock) {
      this._dispatchMockFixtures(channel, cb);
    } else {
      liveSubscriptions.set(channel, (liveSubscriptions.get(channel) ?? 0) + 1);
      this._send(JSON.stringify({ v: IPC_VERSION, type: 'subscribe', channel }));
    }

    return () => {
      if (!this._subs.includes(entry)) return;
      this._subs = this._subs.filter((s) => s !== entry);
      if (this._isMock) return;
      const remaining = (liveSubscriptions.get(channel) ?? 1) - 1;
      if (remaining > 0) {
        liveSubscriptions.set(channel, remaining);
      } else {
        liveSubscriptions.delete(channel);
        this._send(JSON.stringify({ v: IPC_VERSION, type: 'unsubscribe', channel }));
      }
    };
  }

  /**
   * Send a typed command and await the correlated reply.
   * Rejects on error envelope or after COMMAND_TIMEOUT_MS.
   */
  command<C extends CommandChannel>(
    channel: C,
    payload: ArgsOf<C>,
  ): Promise<ReplyOf<C>> {
    if (this._isMock) {
      return Promise.reject(
        new Error(`[ipc:mock] no fixture command handler for "${channel}"`),
      );
    }

    const id = `cmd-${++sharedCounter}`;
    return new Promise<ReplyOf<C>>((resolve, reject) => {
      const timer = setTimeout(() => {
        this._inflight.delete(id);
        reject(new Error(`[ipc] command timeout: ${channel} (id=${id})`));
      }, COMMAND_TIMEOUT_MS);

      this._inflight.set(id, {
        resolve: resolve as (v: unknown) => void,
        reject,
        timer,
      });
      this._send(JSON.stringify({ v: IPC_VERSION, type: 'command', id, channel, payload }));
    });
  }

  private _dispatch(envelope: IpcEnvelope): void {
    switch (envelope.type) {
      case 'event': {
        const ev = envelope as EventEnvelope;
        for (const sub of this._subs) {
          if (channelMatches(sub.channel, ev.channel)) {
            try {
              sub.cb(ev.payload);
            } catch (err) {
              console.error('[ipc] subscriber error:', err);
            }
          }
        }
        break;
      }
      case 'reply': {
        const r = envelope as ReplyEnvelope;
        const entry = this._inflight.get(r.id);
        if (entry) {
          clearTimeout(entry.timer);
          this._inflight.delete(r.id);
          entry.resolve(r.payload);
        }
        break;
      }
      case 'error': {
        const e = envelope as ErrorEnvelope;
        const entry = this._inflight.get(e.id);
        if (entry) {
          clearTimeout(entry.timer);
          this._inflight.delete(e.id);
          entry.reject(
            new Error(`[ipc] ${e.payload.code}: ${e.payload.message}`),
          );
        } else if (!wasSentHere(e.id)) {
          console.error('[ipc] unsolicited error from broker:', e.payload);
        }
        break;
      }
      // subscribe / unsubscribe / command are outbound-only; ignore if echoed.
    }
  }

  private _dispatchMockFixtures(
    channel: string,
    cb: (payload: unknown) => void,
  ): void {
    import('./fixtures/index.ts')
      .then(({ fixtures }) => {
        for (const [ch, payload] of Object.entries(fixtures)) {
          if (channelMatches(channel, ch)) {
            // Queue after current microtask to match real broker behaviour.
            queueMicrotask(() => cb(payload));
          }
        }
      })
      .catch(() => {
        console.warn(`[ipc:mock] no fixture for channel: ${channel}`);
      });
  }
}

// --- Store helper ---

/**
 * Thin reactive wrapper around a single event channel subscription.
 * Holds the last-seen value and notifies listeners on every update.
 */
export class Store<T> {
  private _value: T | undefined = undefined;
  private readonly _listeners = new Set<(v: T) => void>();
  private readonly _unsub: () => void;

  constructor(client: IpcClient, channel: EventChannel) {
    this._unsub = (client.subscribe as (ch: string, cb: (v: T) => void) => () => void)(
      channel,
      (payload: T) => {
        this._value = payload;
        for (const fn of this._listeners) fn(payload);
      },
    );
  }

  get(): T | undefined {
    return this._value;
  }

  /** Subscribe to future values. Fires immediately with the current value if one exists. */
  on(cb: (v: T) => void): () => void {
    this._listeners.add(cb);
    if (this._value !== undefined) cb(this._value);
    return () => this._listeners.delete(cb);
  }

  dispose(): void {
    this._unsub();
    this._listeners.clear();
  }
}

/** Convenience factory: `store(ipc, 'audio.sink.default')` */
export function store<C extends EventChannel>(
  client: IpcClient,
  channel: C,
): Store<PayloadOf<C>> {
  return new Store<PayloadOf<C>>(client, channel);
}

// --- Singleton ---

/** Auto-detected singleton: live when running inside Splinter, mock otherwise. */
export const ipc = IpcClient.create();
