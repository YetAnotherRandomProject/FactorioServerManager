<!-- Vue d'une surface : glisser, molette ou pincement, clavier ; n'affiche que les images visibles. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import { Maximize, Minus, Plus } from '@lucide/svelte';
	import { t } from '#lib/i18n/index.ts';
	import { TILE_SIDE, worldMap, type MapSurface } from '#lib/mock/map.svelte.ts';
	import { IconButton } from '#lib/ui/index.ts';

	interface Props {
		saveId: string;
		surface: MapSurface;
		name: string;
	}

	let { saveId, surface, name }: Props = $props();

	const MAX_SCALE = 16;

	let width = $state(0);
	let height = $state(0);
	/** Case au centre de la vue, et pixels par case. */
	let cx = $state(0);
	let cy = $state(0);
	let scale = $state(1);
	let cursor = $state<{ x: number; y: number } | null>(null);
	let fitted = false;

	const fitScale = $derived.by(() => {
		const [x0, y0, x1, y1] = surface.bounds;
		return Math.min(MAX_SCALE, width / (x1 - x0), height / (y1 - y0)) * 0.96;
	});

	function fit() {
		const [x0, y0, x1, y1] = surface.bounds;
		cx = (x0 + x1) / 2;
		cy = (y0 + y1) / 2;
		scale = fitScale;
	}

	// Vue d'ensemble à l'ouverture ; un nouveau dessin garde ensuite la vue en place.
	$effect(() => {
		if (width > 0 && height > 0 && !fitted) {
			fitted = true;
			untrack(fit);
		}
	});

	const level = $derived(Math.max(0, Math.min(surface.levels.length - 1, Math.floor(-Math.log2(scale)))));
	const tiles = $derived.by(() => {
		const known = surface.levels[level] ?? {};
		const span = TILE_SIDE * 2 ** level;
		const size = span * scale;
		const out: { key: string; url: string; left: number; top: number; size: number }[] = [];
		const [hw, hh] = [width / 2 / scale, height / 2 / scale];
		for (let y = Math.floor((cy - hh) / span); y <= Math.floor((cy + hh) / span); y++) {
			for (let x = Math.floor((cx - hw) / span); x <= Math.floor((cx + hw) / span); x++) {
				const key = `${x}_${y}`;
				if (known[key]) out.push({ key: `${level}/${key}`, url: worldMap.tileUrl(saveId, surface, level, key), left: width / 2 + (x * span - cx) * scale, top: height / 2 + (y * span - cy) * scale, size });
			}
		}
		return out;
	});

	/** Zoome en gardant sous (px, py) la même case. */
	function zoom(factor: number, px = width / 2, py = height / 2) {
		const next = Math.max(Math.min(fitScale, 1) / 2, Math.min(MAX_SCALE, scale * factor));
		const [dx, dy] = [px - width / 2, py - height / 2];
		move(cx + dx / scale - dx / next, cy + dy / scale - dy / next);
		scale = next;
	}

	/** Le centre reste sur la surface. */
	function move(x: number, y: number) {
		const [x0, y0, x1, y1] = surface.bounds;
		cx = Math.max(x0, Math.min(x1, x));
		cy = Math.max(y0, Math.min(y1, y));
	}

	const fingers = new Map<number, { x: number; y: number }>();
	const place = (e: MouseEvent) => {
		const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
		return { x: e.clientX - r.left, y: e.clientY - r.top };
	};
	const spread = () => {
		const [a, b] = [...fingers.values()];
		return a && b ? { d: Math.hypot(a.x - b.x, a.y - b.y), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 } : null;
	};

	function down(e: PointerEvent) {
		if (e.button !== 0) return;
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
		fingers.set(e.pointerId, place(e));
	}

	function drag(e: PointerEvent) {
		const p = place(e);
		cursor = { x: Math.floor(cx + (p.x - width / 2) / scale), y: Math.floor(cy + (p.y - height / 2) / scale) };
		const old = fingers.get(e.pointerId);
		if (!old) return;
		const before = spread();
		fingers.set(e.pointerId, p);
		const after = spread();
		if (before && after) {
			move(cx - (after.x - before.x) / scale, cy - (after.y - before.y) / scale);
			if (before.d > 0) zoom(after.d / before.d, after.x, after.y);
		} else {
			move(cx - (p.x - old.x) / scale, cy - (p.y - old.y) / scale);
		}
	}

	const up = (e: PointerEvent) => fingers.delete(e.pointerId);

	/** `wheel` posé à la main : Svelte l'écoute en mode passif, la page défilerait avec. */
	function wheel(node: HTMLElement) {
		const on = (e: WheelEvent) => {
			e.preventDefault();
			const r = node.getBoundingClientRect();
			zoom(2 ** (-e.deltaY / (e.deltaMode === 1 ? 8 : 300)), e.clientX - r.left, e.clientY - r.top);
		};
		node.addEventListener('wheel', on, { passive: false });
		return () => node.removeEventListener('wheel', on);
	}

	function key(e: KeyboardEvent) {
		if (e.ctrlKey || e.metaKey || e.altKey) return;
		const step = 80 / scale;
		const actions: Record<string, () => void> = {
			ArrowLeft: () => move(cx - step, cy),
			ArrowRight: () => move(cx + step, cy),
			ArrowUp: () => move(cx, cy - step),
			ArrowDown: () => move(cx, cy + step),
			'+': () => zoom(1.5),
			'=': () => zoom(1.5),
			'-': () => zoom(1 / 1.5),
			'0': fit
		};
		const action = actions[e.key];
		if (!action) return;
		e.preventDefault();
		action();
	}
</script>

<div class="frame">
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class="view"
		role="application"
		aria-label={t('carte.view', { name })}
		tabindex="0"
		bind:clientWidth={width}
		bind:clientHeight={height}
		{@attach wheel}
		onpointerdown={down}
		onpointermove={drag}
		onpointerup={up}
		onpointercancel={up}
		onpointerleave={() => (cursor = null)}
		onkeydown={key}
	>
		{#each tiles as tile (tile.key)}
			<img src={tile.url} alt="" draggable="false" class:crisp={scale >= 1} style:left="{tile.left}px" style:top="{tile.top}px" style:width="{tile.size + 0.5}px" style:height="{tile.size + 0.5}px" />
		{/each}
	</div>
	<div class="zoom">
		<IconButton icon={Plus} label={t('carte.zoomIn')} size="sm" variant="default" onclick={() => zoom(1.5)} />
		<IconButton icon={Minus} label={t('carte.zoomOut')} size="sm" variant="default" onclick={() => zoom(1 / 1.5)} />
		<IconButton icon={Maximize} label={t('carte.fit')} size="sm" variant="default" onclick={fit} />
	</div>
	{#if cursor}<div class="cursor mono">{cursor.x}, {cursor.y}</div>{/if}
</div>

<style>
	.frame {
		position: relative;
		min-width: 0;
	}

	.view {
		position: relative;
		overflow: hidden;
		height: 100%;
		background: #0b0b0b;
		cursor: grab;
		touch-action: none;
		user-select: none;
	}

	.view:active {
		cursor: grabbing;
	}

	.view:focus-visible {
		outline: 2px solid var(--c-orange);
		outline-offset: -2px;
	}

	img {
		position: absolute;
		max-width: none;
		pointer-events: none;
	}

	.crisp {
		image-rendering: pixelated;
	}

	.zoom {
		position: absolute;
		top: var(--sp-2);
		right: var(--sp-2);
		display: grid;
		gap: var(--sp-1);
	}

	.cursor {
		position: absolute;
		left: var(--sp-2);
		bottom: var(--sp-2);
		padding: 2px var(--sp-2);
		background: rgb(0 0 0 / 0.7);
		font-size: var(--fs-xs);
		pointer-events: none;
	}
</style>
