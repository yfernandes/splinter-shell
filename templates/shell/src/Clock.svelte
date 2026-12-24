<script lang="ts">
	import { channel } from "./channel.svelte";

	const settings = channel("config.settings");
	let now = $state(new Date());

	// The clock shows minutes, so it wakes once a minute, on the minute, and not every second.
	// An idle shell should not keep the CPU awake.
	$effect(() => {
		let timer: ReturnType<typeof setTimeout>;
		const tick = () => {
			now = new Date();
			timer = setTimeout(tick, 60_000 - (Date.now() % 60_000));
		};
		tick();
		return () => clearTimeout(timer);
	});

	// No `Intl` on Splinter, so `toLocaleTimeString` can't format: build the text by hand.
	const text = $derived.by(() => {
		const minutes = String(now.getMinutes()).padStart(2, "0");
		if (settings.value?.clock_format === "12h") {
			return `${now.getHours() % 12 || 12}:${minutes} ${now.getHours() < 12 ? "AM" : "PM"}`;
		}
		return `${String(now.getHours()).padStart(2, "0")}:${minutes}`;
	});
</script>

<span>{text}</span>
