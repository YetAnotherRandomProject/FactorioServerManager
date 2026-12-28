<!--
	Problèmes de la liste de mods, brouillon compris : une ligne par problème, un bouton par
	solution avec ses conséquences, « Tout corriger » (ne désactive jamais un mod sans demander)
	et test des mods (ModTest).
-->
<script lang="ts">
	import { CircleCheck, RefreshCw, TriangleAlert, Wrench } from '@lucide/svelte';
	import type { CheckPlan } from '#lib/mock/modcheck.ts';
	import type { Pack } from '#lib/mock/types.ts';
	import { Alert, Button, Panel, Spinner, toast } from '#lib/ui/index.ts';
	import { tm } from '../labels.ts';
	import { packs } from '../packs.svelte.ts';
	import IssueList from './IssueList.svelte';
	import ModTest from './ModTest.svelte';

	interface Props {
		pack: Pack;
		canEdit: boolean;
		/** Analyse du brouillon ; null tant qu'elle n'est pas arrivée. */
		plan: CheckPlan | null;
		checking: boolean;
		/** L'analyse a échoué. */
		failed: boolean;
	}

	let { pack, canEdit, plan, checking, failed }: Props = $props();

	let fixing = $state(false);

	const issues = $derived(plan?.issues ?? []);
	const fixable = $derived(issues.filter((i) => i.actions.some((a) => a.auto)).length);
	const draft = $derived(packs.draftOf(pack.id));

	async function fixAll() {
		fixing = true;
		try {
			const result = await packs.check(pack.id, packs.draftOf(pack.id), { fix: true });
			if (result.changes.length) packs.applyChanges(pack.id, result.changes);
			const left = result.issues.length;
			if (!result.changes.length) toast.warn(tm('problems.fixedNone'));
			else if (left) toast.warn(tm('problems.fixedSome', { count: result.changes.length, left }));
			else toast.success(tm('problems.fixedAll', { count: result.changes.length }));
		} catch {
			toast.error(tm('problems.failed'));
		} finally {
			fixing = false;
		}
	}

	function disableCulprit(name: string) {
		packs.editDraft(pack.id, (mods) => mods.map((m) => (m.name === name ? { ...m, enabled: false } : m)));
	}
</script>

<Panel
	title={tm('problems.title')}
	subtitle={plan ? (issues.length ? tm('problems.count', { count: issues.length }) : tm('problems.none')) : undefined}
	icon={issues.length ? TriangleAlert : CircleCheck}
>
	{#snippet actions()}
		{#if checking}<Spinner size={14} label={tm('problems.checking')} />{/if}
		{#if canEdit}
			{#if fixable}
				<Button size="sm" variant="confirm" icon={Wrench} loading={fixing} disabled={checking} onclick={fixAll}>{tm('problems.fixAll')}</Button>
			{/if}
		{/if}
	{/snippet}

	<div class="stack">
		{#if failed}
			<Alert kind="error" compact>
				{tm('problems.failed')}
				{#snippet actions()}<Button size="sm" icon={RefreshCw} onclick={() => packs.checkTick++}>{tm('problems.retry')}</Button>{/snippet}
			</Alert>
		{:else if !plan}
			<p class="dim small">{tm('problems.checking')}</p>
		{:else}
			{#if plan.unknown.length}
				<Alert kind="warn" compact>{tm(plan.offline ? 'problems.offline' : 'problems.unknown', { mods: plan.unknown.join(', ') })}</Alert>
			{/if}
			{#if issues.length}
				<div class="scroll"><IssueList {pack} {issues} {canEdit} /></div>
				{#if canEdit}<p class="dim small">{tm('problems.disableNote')}</p>{/if}
			{:else}
				<p class="ok">{tm('problems.noneText')}</p>
			{/if}
		{/if}

		<ModTest packId={pack.id} branch={pack.branch} mods={draft} {canEdit} ondisable={disableCulprit} />
	</div>
</Panel>

<style>
	.scroll {
		max-height: 340px;
		overflow-y: auto;
	}

	.small {
		font-size: var(--fs-xs);
	}

	.ok {
		color: var(--c-ok);
	}
</style>
