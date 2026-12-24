<script lang="ts">
	import { ipc } from "@splinter-shell/sdk";
	import { channel, send } from "./channel.svelte";

	const sinks = channel("audio.sinks");
	const defaults = channel("audio.default");

	// The default sink's name is on one channel and its volume on another. Without PipeWire neither
	// publishes and `sink` stays undefined, which hides the whole control.
	const sink = $derived(sinks.value?.nodes.find((node) => node.name === defaults.value?.sink));

	// A fast wheel sends several steps before PipeWire reports the first one back. Each step starts
	// from the volume asked for last, or the later ones would all start from the old volume.
	let asked: number | undefined;
	$effect(() => {
		void sink?.volume;
		asked = undefined;
	});

	// 1 is 100 %, the volume the sound card is rated for. Higher amplifies, so the bar stops there.
	const setVolume = (volume: number) => {
		if (!sink) return;
		asked = Math.min(1, Math.max(0, volume));
		send(ipc.command("audio.set_volume", { id: sink.id, volume: asked }));
	};
	const toggleMute = () => {
		if (sink) send(ipc.command("audio.set_mute", { id: sink.id, muted: !sink.muted }));
	};
</script>

{#if sink}
	<div class={sink.muted ? "volume muted" : "volume"} onwheel={(event) => setVolume((asked ?? sink.volume) + (event.deltaY < 0 ? 0.05 : -0.05))}>
		<button onclick={toggleMute}>{sink.muted ? "Muted" : "Vol"}</button>
		<!-- A click on the track sets the volume where it landed. -->
		<button
			class="track"
			aria-label="Set volume"
			onclick={(event) => {
				const rect = event.currentTarget.getBoundingClientRect();
				setVolume((event.clientX - rect.left) / rect.width);
			}}
		>
			<div class="fill" style:width="{Math.round(Math.min(1, sink.volume) * 100)}%"></div>
		</button>
		<span class="percent">{Math.round(sink.volume * 100)}%</span>
	</div>
{/if}

<style>
	.volume {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	button {
		min-width: 44px;
		padding: 0;
		text-align: left;
		border: none;
		background: transparent;
		color: inherit;
		font: inherit;
	}
	.track {
		width: 80px;
		height: 8px;
		border-radius: 4px;
		background: #45475a;
		overflow: hidden;
	}
	.fill {
		height: 100%;
		background: #89b4fa;
	}
	.muted .fill {
		background: #6c7086;
	}
	.percent {
		min-width: 36px;
		text-align: right;
	}
</style>
