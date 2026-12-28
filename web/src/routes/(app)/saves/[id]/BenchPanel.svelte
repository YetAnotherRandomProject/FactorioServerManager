<!-- Analyse des performances d'une save (`--benchmark` sur une copie) : temps par partie du jeu. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { Gauge, Timer, TrendingUp, Zap } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatDate, formatNumber, formatPercent, formatRelative, t } from '#lib/i18n/index.ts';
	import { suivi, type BenchPart, type BenchStatus } from '#lib/mock/suivi.svelte.ts';
	import type { Save } from '#lib/mock/types.ts';
	import { Alert, Button, EmptyState, Panel, ProgressBar, StatTile } from '#lib/ui/index.ts';

	interface Props {
		save: Save;
		canManage: boolean;
	}

	let { save, canManage }: Props = $props();

	let status = $state<BenchStatus>({ running: false, message: '', error: null, report: null });
	let starting = $state(false);
	let error = $state<string | null>(null);
	let mounted = true;

	const report = $derived(status.report);
	const ups = $derived(report ? Math.min(60, 1000 / Math.max(report.avg_ms, 0.001)) : 0);

	async function follow() {
		while (mounted) {
			try {
				status = await suivi.benchStatus(save.id);
			} catch (e) {
				error = e instanceof Error ? e.message : String(e);
				return;
			}
			if (!status.running) return;
			await new Promise((r) => setTimeout(r, 1200));
		}
	}

	async function run() {
		starting = true;
		error = null;
		try {
			await suivi.startBench(save.id);
			void follow();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			starting = false;
		}
	}

	function detail(p: BenchPart, total: number): string {
		return t('suivi.bench.ms', { ms: formatNumber(p.ms, { maximumFractionDigits: 2 }), percent: formatPercent(p.ms / total) });
	}

	onMount(() => {
		void follow();
		return () => (mounted = false);
	});
</script>

<Panel title={t('suivi.bench.title')} icon={Gauge} subtitle={t('suivi.bench.subtitle')}>
	{#snippet actions()}
		{#if canManage}
			<Button size="sm" variant="primary" icon={Gauge} loading={starting || status.running} disabled={save.status !== 'ready'} onclick={run}>{t(report ? 'suivi.bench.again' : 'suivi.bench.run')}</Button>
		{/if}
	{/snippet}
	<div class="stack">
		<p class="dim small">{t('suivi.bench.intro')}</p>
		{#if status.running}
			<ProgressBar indeterminate label={status.message || t('suivi.bench.running')} status="info" size="sm" />
		{:else if error || status.error}
			<Alert kind="error" title={t('suivi.bench.failed')}>{error ?? status.error}</Alert>
		{/if}
		{#if report}
			<div class="tiles">
				<StatTile label={t('suivi.bench.ups')} icon={Zap} value={formatNumber(ups, { maximumFractionDigits: 0 })} status={ups >= 59.5 ? 'ok' : ups >= 45 ? 'warn' : 'error'} hint={t('suivi.bench.upsHint')} />
				<StatTile label={t('suivi.bench.avg')} icon={Timer} value={formatNumber(report.avg_ms, { maximumFractionDigits: 2 })} unit="ms" hint={t('suivi.bench.avgHint')} />
				<StatTile label={t('suivi.bench.max')} icon={TrendingUp} value={formatNumber(report.max_ms, { maximumFractionDigits: 1 })} unit="ms" />
			</div>
			{#if report.unmeasured?.length}<Alert kind="warn" compact>{t('suivi.bench.unmeasured', { mods: report.unmeasured.join(', ') })}</Alert>{/if}
			<h3>{t('suivi.bench.part')}</h3>
			<div class="bars">
				{#each report.groups.filter((g) => g.ms >= 0.005) as g (g.id)}
					<ProgressBar value={Math.min(100, (g.ms / report.avg_ms) * 100)} label={t(`suivi.bench.groups.${g.id}`)} detail={detail(g, report.avg_ms)} size="sm" />
				{/each}
			</div>
			<p class="dim small">{t('suivi.bench.partNote')}</p>
			<details>
				<summary>{t('suivi.bench.details')}</summary>
				<ul class="raw">
					{#each report.details as d (d.id)}<li><span class="mono">{d.id}</span><span>{detail(d, report.avg_ms)}</span></li>{/each}
				</ul>
			</details>
			<p class="dim small">
				{t('suivi.bench.info', { file: report.file, date: formatDate(report.file_at * 1000), version: report.game, when: formatRelative(report.at * 1000, clock.now) })}
			</p>
		{:else if !status.running && !status.error}
			<EmptyState compact icon={Gauge} title={t('suivi.bench.none')} />
		{/if}
	</div>
</Panel>

<style>
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
		gap: var(--sp-3);
	}

	h3 {
		margin: 0;
		font-size: var(--fs-md);
	}

	.bars {
		display: grid;
		gap: var(--sp-3);
	}

	.raw {
		margin: var(--sp-2) 0 0;
		padding: 0;
		list-style: none;
		font-size: var(--fs-sm);
	}

	.raw li {
		display: flex;
		justify-content: space-between;
		gap: var(--sp-3);
	}

	summary {
		cursor: pointer;
	}

	.small {
		font-size: var(--fs-sm);
	}
</style>
