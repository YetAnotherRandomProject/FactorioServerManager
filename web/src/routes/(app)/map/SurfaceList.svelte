<!-- Liste latérale des surfaces : recherche, règle de regroupement (vaisseaux), groupes repliables. -->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { ChevronDown, ChevronRight, ChevronsDownUp, ChevronsUpDown, Globe, Map as MapIcon, Rocket, Search } from '@lucide/svelte';
	import { i18n, t } from '#lib/i18n/index.ts';
	import type { MapSurface } from '#lib/mock/map.svelte.ts';
	import { IconButton, Select, TextInput } from '#lib/ui/index.ts';
	import SurfaceIcon from './SurfaceIcon.svelte';
	import { GROUP_RULES, groupItems, matches, otherGroups, planetGroups, toItem, type GroupRule, type SurfaceGroup, type SurfaceTab } from './surfaces.ts';

	interface Props {
		surfaces: MapSurface[];
		tab: SurfaceTab;
		selected: number;
		iconUrl: (key: string) => string | null;
		onselect: (id: number) => void;
	}

	let { surfaces, tab, selected, iconUrl, onselect }: Props = $props();

	const KEY = 'fmm.map.group';
	const saved = localStorage.getItem(KEY) as GroupRule | null;

	let query = $state('');
	let rule = $state<GroupRule>(saved && GROUP_RULES.includes(saved) ? saved : 'auto');
	/** Au-delà, les groupes s'ouvrent repliés, sauf celui de la surface affichée à l'arrivée. */
	const LONG = 30;
	const first = untrack(() => selected);
	let list = $state<HTMLElement>();

	/** Groupes repliés ou dépliés à la main. */
	let closed = $state<Record<string, boolean>>({});

	const ships = $derived(tab === 'ships');
	const items = $derived(surfaces.map((s) => toItem(s, i18n.locale)));
	const found = $derived(query.trim() ? items.filter((i) => matches(i, query.trim())) : items);
	const groups = $derived(ships ? groupItems(found, rule) : tab === 'others' ? otherGroups(found) : planetGroups(found));
	const named = $derived(groups.filter((g) => g.label !== null));
	const allClosed = $derived(named.length > 0 && named.every(isClosed));
	/** Une recherche montre toujours ses résultats. */
	function isClosed(group: SurfaceGroup): boolean {
		if (query.trim()) return false;
		return closed[group.key] ?? (items.length > LONG && !group.items.some((i) => i.surface.id === first));
	}

	onMount(() => {
		const active = list?.querySelector<HTMLElement>('[aria-current]');
		if (list && active) list.scrollTop = active.offsetTop - list.offsetTop - list.clientHeight / 2;
	});

	function toggleAll() {
		const value = !allClosed;
		closed = Object.fromEntries(named.map((g) => [g.key, value]));
	}
</script>

<div class="side">
	<div class="tools">
		<TextInput bind:value={query} type="search" size="sm" icon={Search} placeholder={t('carte.search')} />
		{#if ships}
			<div class="rule">
				<Select bind:value={rule} options={GROUP_RULES.map((r) => ({ value: r, label: t(`carte.group.${r}`) }))} label={t('carte.group.label')} size="sm" onchange={(v) => localStorage.setItem(KEY, v)} />
				{#if named.length}
					<IconButton icon={allClosed ? ChevronsUpDown : ChevronsDownUp} label={t(allClosed ? 'carte.group.open' : 'carte.group.close')} size="sm" disabled={!!query.trim()} onclick={toggleAll} />
				{/if}
			</div>
		{/if}
	</div>
	<nav bind:this={list} aria-label={t(`carte.${tab}`)}>
		{#each groups as group (group.key)}
			{#if group.label !== null || named.length > 0}
				{#if group.label !== null}
					{@const Chevron = isClosed(group) ? ChevronRight : ChevronDown}
					<button type="button" class="group" aria-expanded={!isClosed(group)} onclick={() => (closed[group.key] = !isClosed(group))}>
						<Chevron size={14} aria-hidden="true" />
						{#if group.icon && iconUrl(group.icon.key)}<SurfaceIcon icon={group.icon} url={iconUrl} />{/if}
						<span class="name">{group.label}</span>
						<span class="count">{group.items.length}</span>
					</button>
				{:else}
					<div class="group rest">{t('carte.group.rest')}<span class="count">{group.items.length}</span></div>
				{/if}
			{/if}
			{#if group.label === null || !isClosed(group)}
				<ul class:nested={group.label !== null}>
					{#each group.items as item (item.surface.id)}
						{@const Icon = ships ? Rocket : item.surface.kind === 'planet' ? Globe : MapIcon}
						{@const planet = item.surface.kind === 'planet' ? { key: `planet/${item.surface.name}`, name: item.surface.name } : null}
						<li>
							<button type="button" class="item" class:active={item.surface.id === selected} aria-current={item.surface.id === selected ? 'true' : undefined} title={item.label} onclick={() => onselect(item.surface.id)}>
								{#if planet && iconUrl(planet.key)}
									<SurfaceIcon icon={planet} url={iconUrl} />
								{:else}
									<Icon size={14} aria-hidden="true" />
								{/if}
								<span class="name">
									{#if item.text}
										{#each item.parts as part, i (i)}{#if typeof part === 'string'}{part}{:else}<SurfaceIcon icon={part} url={iconUrl} />{/if}{/each}
									{:else}
										<!-- Rien que des icônes : leur nom aide à s'y retrouver. -->
										{#each item.icons as icon, i (i)}{#if iconUrl(icon.key)}<SurfaceIcon {icon} url={iconUrl} />{/if}{/each}
										{item.label}
									{/if}
								</span>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
		{:else}
			<p class="dim none">{t('carte.noMatch')}</p>
		{/each}
	</nav>
</div>

<style>
	.side {
		display: flex;
		flex-direction: column;
		min-height: 0;
		height: 100%;
		border-right: 1px solid var(--c-divider);
	}

	.tools {
		display: grid;
		gap: var(--sp-2);
		padding: var(--sp-2);
		border-bottom: 1px solid var(--c-divider);
	}

	.rule {
		display: flex;
		align-items: end;
		gap: var(--sp-1);
	}

	.rule > :global(:first-child) {
		flex: 1;
		min-width: 0;
	}

	nav {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: var(--sp-1);
	}

	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.nested {
		padding-left: var(--sp-3);
	}

	button,
	.rest {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
		width: 100%;
		padding: 5px var(--sp-2);
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		font-size: var(--fs-sm);
		text-align: left;
	}

	button {
		cursor: pointer;
	}

	button:hover {
		background: rgb(255 255 255 / 0.07);
	}

	button:focus-visible {
		outline: 2px solid var(--c-orange);
		outline-offset: -2px;
	}

	button > :global(svg) {
		flex: none;
	}

	.group {
		font-weight: 700;
	}

	.rest {
		margin-top: var(--sp-1);
		opacity: 0.7;
	}

	.active,
	.active:hover {
		background: var(--c-orange);
		color: var(--c-text-inverse);
		font-weight: 700;
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.count {
		margin-left: auto;
		font-weight: 400;
		font-size: var(--fs-xs);
		opacity: 0.8;
	}

	.none {
		padding: var(--sp-3);
		font-size: var(--fs-sm);
	}
</style>
