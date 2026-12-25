<script lang="ts">
	import { ipc } from "@splinter-shell/sdk";
	import type { HyprlandWorkspace } from "@splinter-shell/sdk";
	import {
		channel,
		send,
	} from "./channel.svelte";

	let { output }: { output: string | null } = $props();

	const workspaces = channel("hyprland.workspaces");
	// `active` on a workspace is true only on the focused monitor, so each bar asks for its own.
	const monitors = channel("hyprland.monitors");

	// Named and special workspaces (the scratchpad) have negative ids. `output` is null when Splinter
	// doesn't know the monitor: show everything then.
	const mine = $derived(
		(workspaces.value?.workspaces ?? [])
			.filter((workspace) => workspace.id > 0 && (output === null || workspace.monitor === output))
			.sort((a, b) => a.id - b.id),
	);
	const activeId = $derived(monitors.value?.monitors.find((monitor) => monitor.name === output)?.active_workspace_id);

	const look = (workspace: HyprlandWorkspace) =>
		workspace.id === activeId || (activeId === undefined && workspace.active)
			? "active"
			: workspace.windows === 0
				? "empty"
				: "";

	// Hyprland 0.55 and later read dispatches as Lua, not as "workspace 3".
	const show = (id: number) => send(ipc.command("hyprland.dispatch", { cmd: `hl.dsp.focus({ workspace = ${id} })` }));
</script>

{#each mine as workspace (workspace.id)}
	<button
		class={look(workspace)}
		onclick={() => show(workspace.id)}
	>
		{workspace.name}
	</button>
{/each}

<style>
	button {
		min-width: 24px;
		margin-right: 4px;
		padding: 2px 6px;
		border: none;
		border-radius: 6px;
		background: transparent;
		color: inherit;
		font: inherit;
	}
	.empty {
		opacity: 0.5;
	}
	.active {
		background: #89b4fa;
		color: #1e1e2e;
		opacity: 1;
	}
</style>
