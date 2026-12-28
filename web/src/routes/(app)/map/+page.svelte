<!-- Carte d'une save : un onglet par planète ou plateforme, redessinée après les sauvegardes. -->
<script lang="ts">
	import { Globe, Layers, Map as MapIcon, RefreshCw, Rocket } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatDate, formatRelative, i18n, t } from '#lib/i18n/index.ts';
	import { server } from '#lib/mock/instance.svelte.ts';
	import { worldMap, type MapStatus } from '#lib/mock/map.svelte.ts';
	import { saves } from '#lib/mock/saves.svelte.ts';
	import { session } from '#lib/mock/session.svelte.ts';
	import { Alert, Button, EmptyState, PageHeader, Panel, ProgressBar, Select, Spinner, Tabs, Toggle } from '#lib/ui/index.ts';
	import MapView from './MapView.svelte';
	import SurfaceList from './SurfaceList.svelte';
	import { toItem, type SurfaceTab } from './surfaces.ts';

	const AUTO_MS = 30_000;

	let chosen = $state('');
	const saveId = $derived(saves.list.some((s) => s.id === chosen) ? chosen : (server.activeSaveId ?? saves.list[0]?.id ?? ''));
	/** Dernier état lu, avec sa save : celui d'une autre save ne s'affiche jamais. */
	let read = $state.raw<{ id: string; status: MapStatus } | null>(null);
	const status = $derived(read?.id === saveId ? read.status : null);
	let error = $state<string | null>(null);
	let starting = $state(false);
	let tab = $state<SurfaceTab>('planets');
	/** Dernière surface choisie dans chaque onglet. */
	let picked = $state<Record<SurfaceTab, number | null>>({ planets: null, ships: null, others: null });

	const map = $derived(status?.map ?? null);
	const lists = $derived({
		planets: (map?.surfaces ?? []).filter((s) => s.kind === 'planet'),
		ships: (map?.surfaces ?? []).filter((s) => s.kind === 'platform'),
		others: (map?.surfaces ?? []).filter((s) => s.kind === 'other')
	});
	/** L'onglet demandé, sauf s'il est vide pour cette save. */
	const shown = $derived(([tab, 'planets', 'ships', 'others'] as const).find((k) => lists[k].length) ?? 'planets');
	const listed = $derived(lists[shown]);
	const surface = $derived(listed.find((s) => s.id === picked[shown]) ?? listed[0]);

	const tabs = $derived([
		{ id: 'planets', label: t('carte.planets'), icon: Globe, badge: lists.planets.length },
		{ id: 'ships', label: t('carte.ships'), icon: Rocket, badge: lists.ships.length, disabled: lists.ships.length === 0 },
		...(lists.others.length ? [{ id: 'others', label: t('carte.others'), icon: Layers, badge: lists.others.length }] : [])
	]);

	/** Rouvre la dernière surface vue dans cet onglet. */
	function openTab(next: string) {
		tab = next as SurfaceTab;
	}
	const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

	/** Suit une save : demande un dessin si utile, puis lit l'état, plus souvent pendant le dessin. */
	$effect(() => {
		const id = saveId;
		error = null;
		if (!id) return;
		let live = true;
		let timer: ReturnType<typeof setTimeout>;
		let asked = 0;
		const follow = async () => {
			try {
				if (!document.hidden && Date.now() - asked >= AUTO_MS) {
					asked = Date.now();
					await worldMap.draw(id, true);
				}
				const next = await worldMap.status(id);
				if (!live) return;
				read = { id, status: next };
				error = null;
			} catch (e) {
				if (live) error = text(e);
			}
			if (live) timer = setTimeout(follow, status?.running ? 1000 : 5000);
		};
		void follow();
		return () => {
			live = false;
			clearTimeout(timer);
		};
	});

	async function draw() {
		const id = saveId;
		starting = true;
		error = null;
		try {
			await worldMap.draw(id, false);
			const next = await worldMap.status(id);
			if (id === saveId) read = { id, status: next };
		} catch (e) {
			error = text(e);
		} finally {
			starting = false;
		}
	}

	async function setBackground(on: boolean) {
		const id = saveId;
		error = null;
		try {
			await worldMap.setBackground(id, on);
		} catch (e) {
			error = text(e);
		}
		const next = await worldMap.status(id).catch(() => null);
		if (next && id === saveId) read = { id, status: next };
	}
</script>

<svelte:head><title>{t('carte.title')} · FMM Server</title></svelte:head>

<div class="stack">
	<PageHeader title={t('carte.title')} icon={MapIcon} description={t('carte.subtitle')}>
		{#snippet actions()}
			{#if saves.list.length > 1}
				<Select bind:value={() => saveId, (v) => (chosen = v)} options={saves.list.map((s) => ({ value: s.id, label: s.name }))} label={t('carte.save')} size="sm" inline />
			{/if}
			{#if saveId}
				<Button icon={RefreshCw} loading={starting || status?.running} onclick={draw}>{t(map ? 'carte.redraw' : 'carte.draw')}</Button>
			{/if}
		{/snippet}
	</PageHeader>

	{#if status?.running}
		<ProgressBar value={status.progress === null ? undefined : Math.round(status.progress * 100)} indeterminate={status.progress === null} label={status.message || t('carte.drawing')} status="info" size="sm" />
	{:else if error || status?.error}
		<Alert kind="error" title={t('carte.failed')}>{error ?? status?.error}</Alert>
	{/if}

	{#if !saveId}
		<Panel><EmptyState icon={MapIcon} title={t('carte.noSave')} /></Panel>
	{:else if map && surface}
		{#if map.icons_issue}<Alert kind="info" compact>{t(map.icons_issue === 'account' ? 'carte.iconsAccount' : 'carte.iconsOffline')}</Alert>{/if}
		{#if surface.truncated}<Alert kind="warn" compact>{t('carte.truncated')}</Alert>{/if}
		<Panel inset>
			<Tabs {tabs} bind:active={() => shown, openTab} label={t('carte.surfaces')} />
			<div class="split">
				{#key `${saveId}/${shown}`}<SurfaceList surfaces={listed} tab={shown} selected={surface.id} iconUrl={(key) => (map ? worldMap.iconUrl(saveId, map, key) : null)} onselect={(id) => (picked[shown] = id)} />{/key}
				{#key `${saveId}/${surface.id}`}<MapView {saveId} {surface} name={toItem(surface, i18n.locale).label} />{/key}
			</div>
		</Panel>
		<p class="dim small">{t('carte.info', { date: formatDate(map.file_at * 1000), when: formatRelative(map.file_at * 1000, clock.now), version: map.game })} {t('carte.auto')}</p>
		{#if session.can('game.manage')}
			<Toggle checked={status?.background ?? true} label={t('carte.background')} description={t('carte.backgroundText')} size="sm" onchange={setBackground} />
		{/if}
	{:else if map}
		<Panel><EmptyState icon={MapIcon} title={t('carte.empty')} /></Panel>
	{:else if status}
		<Panel><EmptyState icon={MapIcon} title={t(status.running ? 'carte.drawing' : 'carte.none')} description={t('carte.noneText')} /></Panel>
	{:else if !error}
		<Spinner label={t('common.ui.loading')} />
	{/if}
</div>

<style>
	.split {
		--map-h: max(320px, calc(100dvh - 330px));
		display: grid;
		grid-template-columns: minmax(200px, 270px) minmax(0, 1fr);
		grid-template-rows: var(--map-h);
	}

	@media (max-width: 800px) {
		.split {
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: 230px var(--map-h);
		}
	}

	.small {
		margin: 0;
		font-size: var(--fs-sm);
	}
</style>
