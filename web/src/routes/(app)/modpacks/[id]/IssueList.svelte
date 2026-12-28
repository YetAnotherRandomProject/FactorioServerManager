<!--
	Liste de problèmes avec un bouton par solution. Un clic modifie le brouillon, jamais la save.
	Utilisée par le panneau Problèmes, l'aperçu avant application et l'ajout d'un mod (sans boutons).
-->
<script lang="ts">
	import { ArrowUpCircle, Eraser, ExternalLink, Plus, Power, PowerOff } from '@lucide/svelte';
	import type { CheckAction, CheckIssue } from '#lib/mock/modcheck.ts';
	import type { Pack } from '#lib/mock/types.ts';
	import { Badge, Button, Tooltip } from '#lib/ui/index.ts';
	import type { Status } from '#lib/ui/types.ts';
	import { tm } from '../labels.ts';
	import { packs } from '../packs.svelte.ts';

	interface Props {
		pack: Pack | undefined;
		issues: CheckIssue[];
		canEdit: boolean;
	}

	let { pack, issues, canEdit }: Props = $props();

	const ICONS = { add: Plus, enable: Power, set_version: ArrowUpCircle, disable: PowerOff, dlc: ExternalLink };

	const saveId = $derived(pack ? packs.savesOf(pack.id)[0]?.id : undefined);

	function status(i: CheckIssue): Status {
		return i.kind === 'found_conflict' ? 'warn' : 'error';
	}

	function label(a: CheckAction): string {
		const text = tm(`problems.action.${a.kind}`, { name: a.name, version: a.version });
		return a.also.length ? `${text} ${tm('problems.also', { count: a.also.length })}` : text;
	}
</script>

<ul role="list">
	{#each issues as issue (`${issue.kind}|${issue.mod}|${issue.dep}`)}
		<li class:warn={status(issue) === 'warn'}>
			<span class="text">
				<Badge status={status(issue)}>{tm(`problems.kind.${issue.kind}`)}</Badge>
				<span>{tm(`problems.issue.${issue.kind}`, { mod: issue.mod, dep: issue.dep, requirement: issue.requirement, found: issue.found })}</span>
			</span>
			{#if canEdit && pack}
				<span class="actions">
					{#each issue.actions as a, i (i)}
						{#if a.kind === 'dlc'}
							{#if saveId}<Button size="sm" icon={ICONS.dlc} href="/saves/{saveId}">{label(a)}</Button>{/if}
						{:else if a.also.length}
							<Tooltip text={tm('problems.alsoHint', { mods: a.also.join(', ') })}>
								<Button size="sm" icon={ICONS[a.kind]} onclick={() => packs.applyChanges(pack.id, a.changes)}>{label(a)}</Button>
							</Tooltip>
						{:else}
							<Button size="sm" variant={a.auto ? 'primary' : undefined} icon={ICONS[a.kind]} onclick={() => packs.applyChanges(pack.id, a.changes)}>{label(a)}</Button>
						{/if}
					{/each}
					{#if issue.kind === 'found_conflict'}
						<Tooltip text={tm('problems.forgetHint')}>
							<Button size="sm" variant="ghost" icon={Eraser} onclick={() => packs.forgetConflict(issue.mod, issue.dep)}>{tm('problems.forget')}</Button>
						</Tooltip>
					{/if}
				</span>
			{/if}
		</li>
	{/each}
</ul>

<style>
	ul {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
	}

	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--sp-2) var(--sp-4);
		flex-wrap: wrap;
		padding: var(--sp-2) var(--sp-3);
		background: var(--c-deep);
		box-shadow: var(--sh-inset);
		border-radius: var(--radius);
		border-left: 3px solid var(--c-error);
	}

	li.warn {
		border-left-color: var(--c-warn);
	}

	.text {
		display: inline-flex;
		align-items: center;
		gap: var(--sp-2);
		flex-wrap: wrap;
		overflow-wrap: anywhere;
	}

	.actions {
		display: inline-flex;
		gap: var(--sp-1);
		flex-wrap: wrap;
	}
</style>
