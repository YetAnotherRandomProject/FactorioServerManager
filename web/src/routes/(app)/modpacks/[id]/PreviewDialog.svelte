<!--
	Résumé d'un changement de mods avant de l'appliquer (PLAN.md §3.4, §6.2) : changements,
	nouveaux problèmes avec leurs solutions, mods retirés (perte d'entités), licences à confirmer.
	Changelogs, avertissements et téléchargements sont repliés sous « Détails ».
	Application : tâche, sauvegarde de la partie en cours, nouvelle révision, redémarrage proposé.
-->
<script lang="ts">
	import {
		ArrowDownToLine,
		CircleAlert,
		Eye,
		FileText,
		Gamepad2,
		ListChecks,
		PackageMinus,
		RotateCcw,
		ScanSearch,
		ShieldAlert,
		Sparkles,
		TriangleAlert,
		Wrench
	} from '@lucide/svelte';
	import { untrack } from 'svelte';
	import { fetchChangelog } from '#lib/api/live.svelte.ts';
	import { mode } from '#lib/api/mode.ts';
	import { formatBytes, t } from '#lib/i18n/index.ts';
	import { server } from '#lib/mock/instance.svelte.ts';
	import { jobs } from '#lib/mock/jobs.svelte.ts';
	import { removedPrototypes, type ChangelogEntry, type ChangesPreview, type PreviewChangelog, type PreviewWarningKind } from '#lib/mock/modpacks-majs.ts';
	import { blocks, listKey, type CheckIssue } from '#lib/mock/modcheck.ts';
	import { sleep } from '#lib/mock/util.ts';
	import type { Pack } from '#lib/mock/types.ts';
	import { Alert, Badge, Button, Checkbox, Diff, Modal, ProgressBar, Segmented, Spinner, TextInput, Textarea, toast } from '#lib/ui/index.ts';
	import type { Status } from '#lib/ui/types.ts';
	import Changelog from '../Changelog.svelte';
	import { toDiffItem, tm } from '../labels.ts';
	import { StaleError, packs, type RestartChoice } from '../packs.svelte.ts';
	import IssueList from './IssueList.svelte';

	interface Props {
		open?: boolean;
		pack: Pack;
		/** Restauration d'une révision (le brouillon contient l'instantané). */
		restoredFrom?: number | null;
		onapplied?: (revision: number) => void;
		/** Retour à la révision précédente, proposé après l'application. */
		onundo?: (revision: number) => void;
	}

	let { open = $bindable(false), pack, restoredFrom = null, onapplied, onundo }: Props = $props();

	let preview = $state<ChangesPreview | null>(null);
	let issues = $state<CheckIssue[]>([]);
	let checkFailed = $state(false);
	let loading = $state(false);
	let fixing = $state(false);
	let applying = $state(false);
	let acked = $state<Record<string, boolean>>({});
	let comment = $state('');
	let restart = $state<RestartChoice>('later');
	let restartAt = $state('04:30');
	let dump = $state<{ running: boolean; progress: number; done: boolean }>({ running: false, progress: 0, done: false });
	let loadId = 0;

	const live = $derived(packs.isLive(pack.id));

	/** Changelogs du serveur réel, chargés à l'ouverture (null : indisponible). */
	let logs = $state<Record<string, ChangelogEntry[] | null | undefined>>({});
	const logKey = (c: PreviewChangelog): string => `${c.name}|${c.from}|${c.to}`;

	function loadLog(c: PreviewChangelog) {
		const k = logKey(c);
		if (!mode.live || logs[k] !== undefined) return;
		// Retour à une version antérieure : on montre ce qui est annulé.
		const [from, to] = c.downgrade ? [c.to, c.from ?? c.to] : [c.from, c.to];
		fetchChangelog(c.name, from, to).then(
			(e) => (logs[k] = e),
			() => (logs[k] = null)
		);
	}

	async function load() {
		const id = ++loadId;
		const mods = packs.draftOf(pack.id);
		loading = true;
		const [result, plan] = await Promise.all([packs.preview(pack.id, mods), packs.check(pack.id, mods).catch(() => null)]);
		if (id !== loadId) return;
		issues = plan?.issues.filter((i) => i.is_new) ?? [];
		checkFailed = !plan;
		acked = Object.fromEntries(result.licences.map((l) => [l.name, acked[l.name] ?? false]));
		preview = result;
		loading = false;
	}

	$effect(() => {
		if (!open) return;
		untrack(() => {
			preview = null;
			acked = {};
			comment = restoredFrom ? tm('preview.restoreComment', { revision: restoredFrom }) : '';
			restart = server.isRunning && !mode.live ? 'empty' : 'later';
			dump = { running: false, progress: 0, done: false };
			applying = false;
		});
	});

	/* Recalculé à l'ouverture et à chaque correction faite d'ici, pas pendant l'application (le brouillon s'y vide). */
	const draftKey = $derived(open ? listKey(packs.draftOf(pack.id)) + packs.checkTick : null);
	$effect(() => {
		if (draftKey !== null) untrack(() => {
			if (!applying) void load();
		});
	});

	async function fixAll() {
		fixing = true;
		try {
			const { changes } = await packs.check(pack.id, packs.draftOf(pack.id), { fix: true });
			if (changes.length) packs.applyChanges(pack.id, changes);
			else toast.warn(tm('problems.fixedNone'));
		} catch {
			toast.error(tm('problems.failed'));
		} finally {
			fixing = false;
		}
	}

	const WARNING_STATUS: Record<PreviewWarningKind, 'warn' | 'info' | 'error'> = {
		pinned: 'warn',
		replacesPatch: 'info',
		downgrade: 'warn',
		neighbour: 'warn',
		portalGone: 'warn',
		hashMismatch: 'warn',
		notServable: 'error',
		patched: 'info'
	};

	const importantCount = $derived(preview?.changelogs.filter((c) => c.important).length ?? 0);
	const unacked = $derived(preview?.licences.filter((l) => !acked[l.name]).length ?? 0);
	const timeInvalid = $derived(restart === 'at' && !/^([01]\d|2[0-3]):[0-5]\d$/.test(restartAt.trim()));
	// Un retour en arrière reste possible même si l'ancien état avait des problèmes.
	const blockingIssues = $derived(restoredFrom ? 0 : issues.filter(blocks).length);
	const blocking = $derived(blockingIssues + unacked + (timeInvalid ? 1 : 0));
	/** Rien à appliquer : le bouton est grisé, sans compter comme un point bloquant (l'encart l'explique). */
	const unchanged = $derived(!!preview && !preview.changes.length);
	const downloadTotal = $derived(preview?.downloads.reduce((n, d) => n + d.size, 0) ?? 0);
	const job = $derived(applying ? jobs.items.find((j) => j.kind === 'apply_changes' && j.target === pack.name && j.status === 'running') : undefined);

	const restartOptions = $derived([
		{ value: 'now' as RestartChoice, label: tm('preview.restart.now') },
		{ value: 'empty' as RestartChoice, label: tm('preview.restart.empty') },
		{ value: 'at' as RestartChoice, label: tm('preview.restart.at') },
		{ value: 'later' as RestartChoice, label: tm('preview.restart.later') }
	]);

	/** Analyse simulée des prototypes supprimés (`--dump-data` avant / après, ~3 s par passage). */
	async function analyse() {
		dump = { running: true, progress: 0, done: false };
		for (let i = 1; i <= 20; i++) {
			await sleep(150);
			dump.progress = i * 5;
		}
		dump = { running: false, progress: 100, done: true };
	}

	async function apply() {
		if (!preview || unchanged || blocking) return;
		applying = true;
		const previous = pack.revision;
		try {
			for (const l of preview.licences) {
				const sha1 = packs.draftOf(pack.id).find((m) => m.name === l.name)?.sha1;
				if (sha1) packs.acknowledge(sha1, l.name, l.licenseTitle);
			}
			const revision = await packs.apply(pack.id, preview, packs.draftOf(pack.id), {
				comment,
				restart: live && server.isRunning && !mode.live ? restart : 'later',
				restartAt: restartAt.trim(),
				restoredFrom: restoredFrom ?? undefined
			});
			open = false;
			// Serveur réel : pas de redémarrage programmé, le changement attend le prochain redémarrage.
			const restartText = !live || !server.isRunning
				? tm('preview.done.noRestart')
				: mode.live
					? tm('preview.done.nextRestart')
					: tm(`preview.done.restart.${restart}`, { time: restartAt.trim() });
			toast.success(restartText, {
				title: restoredFrom ? tm('preview.done.restored', { revision, from: restoredFrom }) : tm('preview.done.title', { revision }),
				timeout: 10_000,
				action: onundo && revision > previous ? { label: tm('preview.done.undo'), onclick: () => onundo(previous) } : undefined
			});
			onapplied?.(revision);
		} catch (error) {
			if (error instanceof StaleError) {
				toast.error(t('common.errors.preview.stale'));
			} else {
				toast.error(tm('preview.failed'));
			}
			void load();
		} finally {
			applying = false;
		}
	}
</script>

{#snippet heading(icon: typeof Eye, label: string, count?: number, status: Status = 'neutral')}
	{@const Icon = icon}
	<h4 class="section-title">
		<Icon size={14} aria-hidden="true" />
		{label}
		{#if count !== undefined}<Badge {status}>{count}</Badge>{/if}
	</h4>
{/snippet}

<Modal
	bind:open
	title={restoredFrom ? tm('preview.titleRestore', { revision: restoredFrom, name: pack.name }) : tm('preview.title', { name: pack.name })}
	icon={restoredFrom ? RotateCcw : Eye}
	size="xl"
	locked={applying}
	closeOnBackdrop={false}
	tone={blockingIssues ? 'danger' : issues.length || preview?.removed.length ? 'warn' : 'default'}
>
	{#if !preview}
		<div class="loading"><Spinner label={tm('preview.computing')} /> <span class="muted">{tm('preview.computing')}</span></div>
	{:else}
		<div class="stack">
			{#if checkFailed}<Alert kind="warn" compact>{tm('problems.failed')}</Alert>{/if}
			{#if preview.changes.length === 0}
				<Alert kind="info">{tm('preview.noChange')}</Alert>
			{/if}

			{#if live}
				<Alert kind="info" icon={Gamepad2} title={tm('preview.liveTitle', { save: server.activeSave?.name ?? '' })}>
					{#if !server.isRunning}{tm('preview.liveStopped')}{:else if mode.live}{tm('preview.liveNextRestart')}{:else if server.distributed}{tm('preview.liveDistributed')}{:else}{tm('preview.liveStopped')}{/if}
				</Alert>
			{/if}

			<section>
				{@render heading(ListChecks, tm('preview.sections.changes'), preview.changes.length)}
				<Diff items={preview.changes.map(toDiffItem)} maxHeight="220px" />
			</section>

			{#if issues.length}
				<section class="stack-sm">
					{@render heading(TriangleAlert, tm('preview.sections.problems'), issues.length, blockingIssues ? 'error' : 'warn')}
					<IssueList {pack} {issues} canEdit={!applying} />
					{#if issues.some((i) => i.actions.some((a) => a.auto))}
						<div><Button size="sm" variant="confirm" icon={Wrench} loading={fixing} onclick={fixAll}>{tm('problems.fixAll')}</Button></div>
					{/if}
					{#if restoredFrom && issues.length}<p class="dim small">{tm('preview.restoreIssues')}</p>{/if}
				</section>
			{/if}

			{#if preview.removed.length}
				<section class="stack-sm">
					<Alert kind="warn" icon={PackageMinus} title={tm('preview.entityLossTitle')}>
						{tm('preview.entityLoss')}
						<span class="mono">{preview.removed.map((r) => `${r.name} ${r.version}`).join(', ')}</span>
					</Alert>
					{#if !mode.live}
						{#if dump.done}
							{#each preview.removed as r (r.name)}
								{@const protos = removedPrototypes(r.name)}
								<div class="protos">
									<span class="mono strong">{r.name}</span>
									{#if protos.length}
										{tm('preview.prototypes', { count: protos.length })}
										<code>{protos.join(', ')}</code>
									{:else}
										<span class="ok">{tm('preview.noPrototype')}</span>
									{/if}
								</div>
							{/each}
						{:else if dump.running}
							<ProgressBar value={dump.progress} label={tm('preview.dumpRunning')} status="info" size="sm" />
						{:else}
							<div><Button size="sm" icon={ScanSearch} onclick={analyse}>{tm('preview.dump')}</Button> <span class="dim small">{tm('preview.dumpHint')}</span></div>
						{/if}
					{/if}
				</section>
			{/if}

			{#if preview.licences.length}
				<section class="stack-sm">
					{@render heading(ShieldAlert, tm('preview.sections.licences'), preview.licences.length, 'warn')}
					{#each preview.licences as l (l.name)}
						<Checkbox
							bind:checked={acked[l.name]}
							label={tm('preview.licenceAck', { name: l.name, version: l.version, licence: l.licenseTitle })}
							description={l.servePublic ? tm('preview.licenceServe') : tm('preview.licenceNeverServe')}
						/>
					{/each}
				</section>
			{/if}

			{#if preview.warnings.length || preview.changelogs.length || preview.downloads.length}
				<details class="more">
					<summary>
						<span class="strong">{tm('preview.details')}</span>
						{#if preview.warnings.length}<Badge status="warn">{tm('preview.detailsWarnings', { count: preview.warnings.length })}</Badge>{/if}
						{#if importantCount}<Badge status="warn" icon={Sparkles}>{tm('preview.importantBadge')}</Badge>{/if}
						{#if preview.downloads.length}<Badge status="neutral">{tm('preview.detailsDownloads', { count: preview.downloads.length })}</Badge>{/if}
					</summary>
					<div class="stack">
						{#each preview.warnings as w, i (i)}
							<Alert kind={WARNING_STATUS[w.kind]} compact>{tm(`preview.warning.${w.kind}`, { name: w.name, ...w.params })}</Alert>
						{/each}
						{#if preview.changelogs.length}
							<section>
								{@render heading(FileText, tm('preview.sections.changelogs'), preview.changelogs.length)}
								<div class="changelogs">
									{#each preview.changelogs as c (c.name)}
										<details open={!mode.live && c.important} ontoggle={(e) => e.currentTarget.open && loadLog(c)}>
											<summary>
												<span class="mono strong">{c.name}</span>
												<span class="mono dim">{c.from ?? '∅'} → {c.to}</span>
												{#if c.important}<Badge status="warn" icon={TriangleAlert}>{tm('preview.importantBadge')}</Badge>{/if}
												{#if c.downgrade}<Badge status="warn">{tm('preview.downgradeBadge')}</Badge>{/if}
											</summary>
											{#if !mode.live}
												<Changelog entries={c.entries} downgrade={c.downgrade} maxHeight="200px" />
											{:else if logs[logKey(c)] === undefined}
												<p class="dim small">{tm('updates.changelogLoading')}</p>
											{:else if logs[logKey(c)] === null}
												<Alert kind="warn" compact>{tm('updates.changelogError')}</Alert>
											{:else}
												<Changelog entries={logs[logKey(c)] ?? []} maxHeight="200px" />
											{/if}
										</details>
									{/each}
								</div>
							</section>
						{/if}
						{#if preview.downloads.length}
							<section class="stack-sm">
								{@render heading(ArrowDownToLine, tm('preview.sections.downloads'), preview.downloads.length, 'info')}
								<ul role="list" class="downloads">
									{#each preview.downloads as d (d.name)}
										<li><span class="mono">{d.name} {d.version}</span>{#if d.size}<span class="dim num">{formatBytes(d.size)}</span>{/if}</li>
									{/each}
								</ul>
								{#if downloadTotal}<p class="dim small">{tm('preview.downloadTotal', { size: formatBytes(downloadTotal) })}</p>{/if}
							</section>
						{/if}
						{#if preview.saves.length > 1}
							<p class="dim small">{tm('preview.sections.saves')} : {preview.saves.map((s) => s.save.name).join(', ')}</p>
						{/if}
					</div>
				</details>
			{/if}

			{#if !mode.live}
				<div class="apply">
					<Textarea label={tm('preview.comment')} bind:value={comment} rows={2} optional maxlength={200} />
					{#if live}
						{#if server.isRunning}
							<div class="stack-sm">
								<Segmented options={restartOptions} bind:value={restart} size="sm" label={tm('preview.restart.label')} />
								{#if restart === 'at'}
									<TextInput label={tm('preview.restart.time')} bind:value={restartAt} size="sm" mono maxlength={5} placeholder="04:30" error={timeInvalid ? tm('preview.restart.timeInvalid') : null} />
								{/if}
								<p class="dim small">{tm(`preview.restart.hint.${restart}`)}</p>
							</div>
						{:else}
							<Alert kind="info" compact>{tm('preview.serverStopped')}</Alert>
						{/if}
					{/if}
				</div>
			{/if}

			{#if applying && job}
				<ProgressBar value={job.progress ?? undefined} label={job.step ? t(job.step.key, job.step.params) : t('common.jobKind.apply_changes')} status="info" />
			{/if}
		</div>
	{/if}

	{#snippet footer()}
		{#if preview && blocking}
			<span class="blocking"><CircleAlert size={14} aria-hidden="true" />{tm('preview.blocking', { count: blocking })}</span>
		{/if}
		<Button onclick={() => (open = false)} disabled={applying}>{t('common.actions.cancel')}</Button>
		<Button variant={restoredFrom ? 'primary' : 'confirm'} icon={restoredFrom ? RotateCcw : ListChecks} loading={applying} disabled={!preview || loading || unchanged || blocking > 0} onclick={apply}>
			{restoredFrom ? tm('preview.applyRestore', { revision: restoredFrom }) : tm('preview.apply', { revision: (preview?.baseRevision ?? pack.revision) + 1 })}
		</Button>
	{/snippet}
</Modal>

<style>
	.loading {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
		padding: var(--sp-5);
		justify-content: center;
	}

	.stack-sm {
		display: flex;
		flex-direction: column;
		gap: var(--sp-2);
	}

	.section-title {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
		font-size: var(--fs-sm);
		color: var(--c-heading);
		margin-bottom: var(--sp-1);
	}

	.changelogs {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
		margin-top: var(--sp-2);
	}

	.more > .stack {
		padding-top: var(--sp-2);
	}

	details summary {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
		cursor: pointer;
		padding: var(--sp-1) 0;
	}

	.downloads {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
		font-size: var(--fs-sm);
	}

	.protos {
		font-size: var(--fs-xs);
		color: var(--c-text-muted);
	}

	.protos code {
		display: block;
		font-family: var(--font-mono);
		color: var(--c-error);
		word-break: break-word;
	}

	.downloads li {
		display: flex;
		justify-content: space-between;
		gap: var(--sp-2);
	}

	.apply {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		gap: var(--sp-4);
		align-items: start;
		padding-top: var(--sp-3);
		border-top: 1px solid var(--c-deep);
	}

	@media (max-width: 1000px) {
		.apply {
			grid-template-columns: 1fr;
		}
	}

	.blocking {
		display: inline-flex;
		align-items: center;
		gap: var(--sp-1);
		color: var(--c-error);
		font-size: var(--fs-sm);
		margin-right: auto;
	}

	.strong {
		font-weight: 700;
	}

	.small {
		font-size: var(--fs-xs);
	}

	.ok {
		color: var(--c-ok);
	}
</style>
