import { ipc } from "@splinter-shell/sdk";
import type { EventChannel, PayloadOf } from "@splinter-shell/sdk";

/**
 * The latest value on a bus channel, as reactive state. Call it while a component initialises:
 * it subscribes then and unsubscribes when the component goes. `value` is undefined until the
 * first one arrives, and stays so if nothing publishes on the channel (no Hyprland, say).
 */
export function channel<C extends EventChannel>(name: C): { readonly value: PayloadOf<C> | undefined } {
	let value = $state<PayloadOf<C>>();
	$effect(() => ipc.subscribe(name, (payload: PayloadOf<C>) => (value = payload)));
	return {
		get value() {
			return value;
		},
	};
}

/** Sends a command and logs a failure. A bar must not break because Hyprland or PipeWire is missing. */
export function send(request: Promise<unknown>): void {
	request.catch((error: unknown) => console.warn(error instanceof Error ? error.message : error));
}
