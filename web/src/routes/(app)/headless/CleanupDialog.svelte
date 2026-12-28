<!--
	Headless : suppression groupée des versions du jeu dont aucune save n'a besoin. Celles qu'une
	version plus récente remplace sont cochées ; la seule version d'une branche sans partie ne
	l'est pas (elle vient peut-être d'être installée pour une nouvelle partie).
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { Trash2 } from '@lucide/svelte';
	import { formatBytes, t } from '#lib/i18n/index.ts';
	import { Badge, Button, Checkbox, EmptyState, Modal, toast } from '#lib/ui/index.ts';
	import { headless } from './headless.svelte.ts';

	interface Props {
		open?: boolean;
	}

	let { open = $bindable(false) }: Props = $props();

	const P = 'partie-headless-copies.headless.cleanup';
	let checked = $state<string[]>([]);
	let working = $state(false);

	const versions = $derived(headless.removable);
	const chosen = $derived(versions.filter((i) => checked.includes(i.version)));
	const size = $derived(chosen.reduce((n, i) => n + i.size, 0));

	$effect(() => {
		if (!open) return;
		untrack(() => {
			checked = versions.filter((i) => headless.superseded(i)).map((i) => i.version);
			working = false;
		});
	});

	function toggle(version: string, on: boolean) {
		checked = on ? [...checked, version] : checked.filter((v) => v !== version);
	}

	async function run() {
		working = true;
		const freed = size;
		const wanted = chosen.map((i) => i.version);
		const count = await headless.removeMany(wanted);
		working = false;
		open = false;
		if (count === wanted.length) toast.success(t(`${P}.done`, { count, size: formatBytes(freed) }));
	}
</script>

<Modal bind:open title={t(`${P}.title`)} icon={Trash2} size="md" tone="danger" locked={working}>
	<div class="stack">
		<p class="muted">{t(`${P}.text`)}</p>
		{#if versions.length === 0}
			<EmptyState compact icon={Trash2} title={t(`${P}.empty`)} />
		{:else}
			<ul class="list" role="list">
				{#each versions as i (i.version)}
					<li>
						<Checkbox checked={checked.includes(i.version)} label={i.version} onchange={(on) => toggle(i.version, on)} />
						<Badge status="neutral">
							{headless.superseded(i) ? t(`${P}.superseded`) : t(`${P}.noSave`, { branch: i.branch })}
						</Badge>
						<span class="num size">{formatBytes(i.size)}</span>
					</li>
				{/each}
			</ul>
			<p class="dim">{t(`${P}.selected`, { count: chosen.length, size: formatBytes(size) })}</p>
		{/if}
	</div>

	{#snippet footer()}
		<Button variant="ghost" disabled={working} onclick={() => (open = false)}>{t('common.actions.cancel')}</Button>
		<Button variant="danger" icon={Trash2} loading={working} disabled={!chosen.length || working} onclick={run}>
			{t(`${P}.confirm`, { count: chosen.length })}
		</Button>
	{/snippet}
</Modal>

<style>
	.list {
		margin: 0;
		padding: 0;
		max-height: 340px;
		overflow: auto;
		background: var(--c-deep);
		box-shadow: var(--sh-inset);
		border-radius: var(--radius);
	}

	.list li {
		display: flex;
		align-items: center;
		gap: var(--sp-3);
		min-height: var(--row-h);
		padding: var(--sp-1) var(--sp-3);
		border-bottom: 1px solid var(--c-divider);
	}

	.size {
		margin-left: auto;
	}
</style>
