<script lang="ts">
	import { ipc, store } from "@splinter-shell/sdk";
	import type { MonitorInfo } from "@splinter-shell/sdk";

	let { output }: { output: string | null } = $props();
	let monitors = $state<MonitorInfo[]>([]);

	// `shell.monitors` is a snapshot of the connected outputs, republished on every change.
	$effect(() => {
		const list = store(ipc, "shell.monitors");
		list.on((value) => (monitors = value.monitors));
		return () => list.dispose();
	});
</script>

<div class="bar" data-output={output}>
	<span class="title">Splinter</span>
	{#each monitors as monitor (monitor.id)}
		<span class="monitor">{monitor.connector} {monitor.width}x{monitor.height}</span>
	{/each}
</div>

<style>
	.bar {
		display: flex;
		align-items: center;
		gap: 16px;
		height: 100%;
		padding: 0 12px;
		background: #1e1e2e;
		color: #cdd6f4;
	}
	.title {
		font-weight: bold;
	}
</style>
