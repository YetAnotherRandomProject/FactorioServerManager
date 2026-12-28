<!-- Nouvelle version du jeu refusée pour cette save : erreur, nouvel essai, ou passage forcé. -->
<script lang="ts">
	import { FastForward, RefreshCw } from '@lucide/svelte';
	import { t } from '#lib/i18n/index.ts';
	import { jobs } from '#lib/mock/jobs.svelte.ts';
	import { suivi } from '#lib/mock/suivi.svelte.ts';
	import type { Save } from '#lib/mock/types.ts';
	import { Alert, Button, ConfirmDialog, toast } from '#lib/ui/index.ts';

	interface Props {
		save: Save;
		canManage: boolean;
	}

	let { save, canManage }: Props = $props();

	let forceOpen = $state(false);
	let busy = $state(false);

	const blocked = $derived(suivi.blocked[save.id]);
	const testing = $derived(jobs.running.some((j) => j.kind === 'upgrade_test'));

	async function decide(action: 'retry' | 'force') {
		if (!blocked) return;
		const { version } = blocked;
		busy = true;
		try {
			await suivi.decideUpgrade(save.id, action);
			if (action === 'retry') toast.info(t('suivi.upgrade.retrying', { version }));
			else toast.success(t('suivi.upgrade.forced', { version }));
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		} finally {
			busy = false;
		}
	}
</script>

{#if blocked}
	<Alert kind="warn" title={t('suivi.upgrade.title', { version: blocked.version, save: save.name })}>
		<p>{t('suivi.upgrade.text', { from: blocked.from })}</p>
		<pre>{blocked.text}</pre>
		{#if blocked.culprits.length}<p>{t('suivi.upgrade.culprits', { mods: blocked.culprits.join(', ') })}</p>{/if}
		{#snippet actions()}
			{#if canManage}
				<Button size="sm" href="/modpacks/{save.packId}">{t('suivi.upgrade.mods')}</Button>
				<Button size="sm" icon={RefreshCw} loading={busy || testing} onclick={() => decide('retry')}>{t('suivi.upgrade.retry')}</Button>
				<Button size="sm" variant="ghost" icon={FastForward} disabled={busy || testing} onclick={() => (forceOpen = true)}>{t('suivi.upgrade.force', { version: blocked.version })}</Button>
			{/if}
		{/snippet}
	</Alert>
	<ConfirmDialog
		bind:open={forceOpen}
		title={t('suivi.upgrade.force', { version: blocked.version })}
		message={t('suivi.upgrade.forceText', { version: blocked.version, from: blocked.from })}
		confirmLabel={t('suivi.upgrade.force', { version: blocked.version })}
		variant="danger"
		onconfirm={() => decide('force')}
	/>
{/if}

<style>
	pre {
		margin: var(--sp-1) 0;
		max-height: 140px;
		overflow: auto;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		font-family: var(--font-mono);
		font-size: var(--fs-xs);
	}
</style>
