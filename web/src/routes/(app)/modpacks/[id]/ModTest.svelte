<!--
	Test des mods, comme dans le mod manager de bureau : bouton, choix de la version du jeu, et
	résultat (erreur, mods cités, recherche du mod incompatible, fichiers introuvables). Partagé
	par la page d'un modpack (brouillon) et celle d'une save (liste enregistrée).
-->
<script lang="ts">
	import { FlaskConical, Search, Square } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatRelative, t } from '#lib/i18n/index.ts';
	import { listKey } from '#lib/mock/modcheck.ts';
	import { compareVersions } from '#lib/mock/saves.ts';
	import type { PackMod } from '#lib/mock/types.ts';
	import { Alert, Button, ProgressBar, Select } from '#lib/ui/index.ts';
	import { headless } from '../../headless/headless.svelte.ts';
	import { tm } from '../labels.ts';
	import { packs } from '../packs.svelte.ts';

	interface Props {
		packId: string;
		branch: string;
		mods: readonly PackMod[];
		canEdit: boolean;
		/** Désactive un mod du brouillon ; absent si la liste n'est pas modifiable ici. */
		ondisable?: (name: string) => void;
	}

	let { packId, branch, mods, canEdit, ondisable }: Props = $props();

	let version = $state('');

	const test = $derived(packs.tests[packId]);
	/** Le résultat affiché porte sur une liste modifiée depuis. */
	const stale = $derived(!!test && !test.running && test.list !== listKey(mods));
	const report = $derived(test && !test.running ? test.report : null);
	const culprit = $derived(report?.culprits[0]?.name);
	const versions = $derived([
		{ value: '', label: t('suivi.modTest.auto') },
		...headless.installs
			.filter((i) => i.branch === branch && i.state === 'ready')
			.map((i) => i.version)
			.sort((a, b) => compareVersions(b, a))
			.map((v) => ({ value: v, label: v }))
	]);
	const missing = $derived(report?.missing ?? []);
	const missingTotal = $derived(report?.missing_total ?? 0);
</script>

<div class="stack">
	{#if canEdit}
		<div class="run">
			<Button size="sm" icon={FlaskConical} disabled={test?.running || mods.length === 0} onclick={() => packs.startTest(packId, mods, null, version || null)}>{t('suivi.modTest.run')}</Button>
			<Select bind:value={version} options={versions} label={t('suivi.modTest.version')} size="sm" inline disabled={test?.running} />
		</div>
	{/if}
	{#if test?.running}
		<div class="test">
			<ProgressBar
				value={test.progress !== null ? Math.round(test.progress * 100) : undefined}
				label={test.message || (test.search ? tm('problems.test.searching', { name: test.search }) : tm('problems.test.running'))}
				status="info"
				size="sm"
			/>
			{#if test.search}
				<Button size="sm" icon={Square} disabled={test.cancelling} onclick={() => packs.cancelTest(packId)}>{tm(test.cancelling ? 'problems.test.cancelling' : 'problems.test.cancel')}</Button>
			{/if}
		</div>
	{:else if test?.error}
		<Alert kind="error" title={tm('problems.test.impossible')}>{test.error}</Alert>
	{:else if report && stale}
		<p class="dim small">{tm('problems.test.stale')}</p>
	{:else if report?.ok}
		<Alert kind="ok" compact title={tm('problems.test.ok', { version: report.game, when: formatRelative(report.at * 1000, clock.now) })}>{tm('problems.test.limits')}</Alert>
		{#if missingTotal > 0}
			<Alert kind="warn" title={t('suivi.modTest.missing', { count: missingTotal })}>
				<p>{t('suivi.modTest.missingText')}</p>
				<ul class="files">
					{#each missing as f (f.file)}
						<li><span class="mono">{f.file}</span> <span class="dim">{t('suivi.modTest.usedBy', { protos: f.protos.join(', ') })}</span></li>
					{/each}
				</ul>
				{#if missingTotal > missing.length}<p class="dim">{t('suivi.modTest.more', { count: missingTotal - missing.length })}</p>{/if}
			</Alert>
		{/if}
	{:else if report}
		<Alert kind="error" title={culprit ? tm('problems.test.failedIn', { name: culprit }) : tm('problems.test.failed')}>
			<p class="dim small">Factorio {report.game}</p>
			<pre>{report.text}</pre>
			{#if report.culprits.length > 1}<p class="small">{tm('problems.test.culprits', { mods: report.culprits.map((c) => `${c.name} ${c.version}`).join(', ') })}</p>{/if}
			{#if report.search}
				<p class="strong">{tm(`problems.test.search.${report.search}`, { a: report.pair[0] ?? '', b: report.pair[1] ?? '' })}</p>
			{/if}
			{#if canEdit && culprit}
				<div class="buttons">
					{#if !report.search || report.search === 'cancelled'}
						<Button size="sm" icon={Search} onclick={() => packs.startTest(packId, mods, culprit, report.game)}>{tm('problems.test.find', { name: culprit })}</Button>
					{/if}
					{#if ondisable && report.search !== 'partner'}
						<Button size="sm" onclick={() => ondisable(culprit)}>{tm('problems.action.disable', { name: culprit })}</Button>
					{/if}
				</div>
				{#if !report.search}<p class="dim small">{tm('problems.test.findHint')}</p>{/if}
			{/if}
		</Alert>
	{/if}
</div>

<style>
	.run {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-3);
	}

	.test {
		display: flex;
		align-items: center;
		gap: var(--sp-3);
	}

	.test > :global(:first-child) {
		flex: 1;
	}

	pre {
		margin: var(--sp-1) 0;
		max-height: 180px;
		overflow: auto;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		font-family: var(--font-mono);
		font-size: var(--fs-xs);
	}

	.files {
		margin: var(--sp-2) 0 0;
		padding-left: var(--sp-5);
		max-height: 180px;
		overflow: auto;
		font-size: var(--fs-xs);
		overflow-wrap: anywhere;
	}

	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--sp-2);
		margin-top: var(--sp-2);
	}

	.strong {
		font-weight: 700;
	}

	.small {
		font-size: var(--fs-xs);
	}
</style>
