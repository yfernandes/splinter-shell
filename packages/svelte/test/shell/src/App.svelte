<script lang="ts">
	let { surface }: { surface: string } = $props();
	let count = $state(0);
	let items = $state<string[]>([]);
</script>

<div class="app" data-surface={surface}>
	<button
		class="add"
		onclick={() => {
			count++;
			items.push(`item ${count}`);
		}}
	>
		{count} clicks
	</button>
	<button class="remove" onclick={() => items.shift()}>remove</button>
	<button class="reverse" onclick={() => items.reverse()}>reverse</button>
	<button class="clear" onclick={() => (items = [])}>clear</button>
	<button class="refill" onclick={() => (items = ["a", "b"])}>refill</button>
	{#if count % 2 === 1}
		<span class="odd">odd</span>
	{/if}
	<ul>
		{#each items as item (item)}
			<li class="item">{item}</li>
		{/each}
	</ul>
</div>

<style>
	.app {
		display: flex;
		gap: 4px;
	}
	.odd {
		color: red;
	}
</style>
