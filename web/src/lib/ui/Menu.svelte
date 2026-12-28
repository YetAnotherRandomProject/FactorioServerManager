<!--
	Menu déroulant (actions secondaires, « … » d'une ligne). Se ferme au clic extérieur et à Échap.
	Affiché au premier plan (popover natif) pour ne jamais être coupé par un tableau ou un panneau
	qui défile ; s'ouvre vers le haut s'il manque de place dessous. Contenu : `items`, ou `children` pour un contenu libre (avec la fonction `close`).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { EllipsisVertical } from '@lucide/svelte';
	import Button from './Button.svelte';
	import type { ButtonVariant, IconComponent, MenuItem, Size } from './types.ts';

	interface Props {
		/** Libellé du bouton déclencheur (sinon icône seule + `ariaLabel`). */
		label?: string;
		ariaLabel?: string;
		icon?: IconComponent;
		variant?: ButtonVariant;
		size?: Size;
		align?: 'left' | 'right';
		items?: MenuItem[];
		children?: Snippet<[() => void]>;
		disabled?: boolean;
	}

	let {
		label,
		ariaLabel,
		icon = EllipsisVertical,
		variant = 'ghost',
		size = 'md',
		align = 'right',
		items = [],
		children,
		disabled = false
	}: Props = $props();

	let open = $state(false);
	let root: HTMLDivElement | undefined = $state();

	/** Place le menu contre son bouton, dans la fenêtre ; `popover` le met au-dessus de tout. */
	function place(node: HTMLDivElement) {
		node.showPopover();
		const update = () => {
			if (!root) return;
			const gap = 4;
			const edge = 8;
			const r = root.getBoundingClientRect();
			// Bouton sorti de l'écran (défilement) : le menu n'a plus d'ancre.
			if (r.bottom < 0 || r.top > window.innerHeight) return close();
			const { offsetWidth: w, scrollHeight: h } = node;
			const below = window.innerHeight - r.bottom - gap - edge;
			const above = r.top - gap - edge;
			const up = h > below && above > below;
			const height = Math.min(h, Math.max(up ? above : below, 80));
			node.style.maxHeight = `${height}px`;
			node.style.top = `${up ? r.top - gap - height : r.bottom + gap}px`;
			const left = align === 'right' ? r.right - w : r.left;
			node.style.left = `${Math.max(edge, Math.min(left, window.innerWidth - w - edge))}px`;
		};
		update();
		const watch = new ResizeObserver(update);
		watch.observe(node);
		window.addEventListener('scroll', update, true);
		window.addEventListener('resize', update);
		return {
			destroy() {
				watch.disconnect();
				window.removeEventListener('scroll', update, true);
				window.removeEventListener('resize', update);
			}
		};
	}

	function close() {
		open = false;
	}

	function onWindowClick(event: MouseEvent) {
		if (open && root && !root.contains(event.target as Node)) close();
	}

	function onKey(event: KeyboardEvent) {
		if (event.key === 'Escape') close();
	}
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKey} />

<div class="menu" bind:this={root}>
	<Button
		{variant}
		{size}
		{icon}
		{disabled}
		pressed={open}
		aria-haspopup="menu"
		aria-expanded={open}
		aria-label={ariaLabel ?? label}
		onclick={() => (open = !open)}
	>
		{#if label}{label}{/if}
	</Button>
	{#if open}
		<div class="popover" role="menu" popover="manual" use:place>
			{#if children}
				{@render children(close)}
			{:else}
				{#each items as item, i (i)}
					{#if item.separator}<hr />{/if}
					{#if item.href && !item.disabled}
						<a role="menuitem" class="item" class:danger={item.danger} href={item.href} onclick={close}>
							{#if item.icon}<item.icon size={14} aria-hidden="true" />{/if}
							{item.label}
						</a>
					{:else}
						<button
							role="menuitem"
							class="item"
							class:danger={item.danger}
							disabled={item.disabled}
							onclick={() => {
								close();
								item.onclick?.();
							}}
						>
							{#if item.icon}<item.icon size={14} aria-hidden="true" />{/if}
							{item.label}
						</button>
					{/if}
				{/each}
			{/if}
		</div>
	{/if}
</div>

<style>
	.menu {
		position: relative;
		display: inline-flex;
	}

	.popover {
		position: fixed;
		inset: auto;
		margin: 0;
		border: 0;
		overflow: auto;
		color: var(--c-text);
		display: flex;
		flex-direction: column;
		min-width: 200px;
		padding: var(--sp-2);
		background: var(--c-frame);
		box-shadow: var(--sh-popover);
		border-radius: var(--radius);
	}

	.item {
		display: flex;
		align-items: center;
		gap: var(--sp-3);
		flex: none;
		height: var(--control-h);
		padding: 0 var(--sp-3);
		font-weight: 600;
		text-align: left;
		color: var(--c-text);
		border-radius: var(--radius);
		white-space: nowrap;
	}

	.item:hover:not(:disabled) {
		color: var(--c-text-inverse);
		background: var(--c-orange);
		text-decoration: none;
	}

	.item:disabled {
		opacity: 0.45;
	}

	.item.danger {
		color: var(--c-error);
	}

	.item.danger:hover:not(:disabled) {
		color: #fff;
		background: var(--c-red);
	}

	hr {
		margin: var(--sp-2) 0;
		height: 1px;
	}
</style>
