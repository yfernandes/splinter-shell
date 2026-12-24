<script lang="ts">
	import Clock from "./Clock.svelte";
	import Volume from "./Volume.svelte";
	import Workspaces from "./Workspaces.svelte";

	// There is one bar per monitor, and Splinter tells each which monitor it is on.
	let { output }: { output: string | null } = $props();
</script>

<div class="bar">
	<div class="left"><Workspaces {output} /></div>
	<Clock />
	<div class="right"><Volume /></div>
</div>

<style>
	.bar {
		display: flex;
		align-items: center;
		height: 100%;
		padding: 0 12px;
		background: #1e1e2e;
		color: #cdd6f4;
		font-size: 14px;
	}
	.left,
	.right {
		display: flex;
		flex: 1;
	}
	.right {
		justify-content: flex-end;
	}
</style>
