<!-- Onglet « Alertes » : seuils d'UPS et de place libre. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { Gauge, HardDrive } from '@lucide/svelte';
	import { t } from '#lib/i18n/index.ts';
	import { session } from '#lib/mock/session.svelte.ts';
	import { suivi, type AlertSettings } from '#lib/mock/suivi.svelte.ts';
	import { Alert, Button, NumberInput, Panel, Spinner, Toggle, toast } from '#lib/ui/index.ts';
	import SaveBar from './SaveBar.svelte';
	import { draftOf, same } from './settings.svelte.ts';

	interface Props {
		ongoto: (tab: string) => void;
	}

	let { ongoto }: Props = $props();

	const canManage = $derived(session.can('settings.manage'));
	let saved = $state<AlertSettings | null>(null);
	let draft = $state<AlertSettings | null>(null);
	let saving = $state(false);
	let error = $state<string | null>(null);
	const valid = $derived(!!draft && [draft.ups_min, draft.ups_minutes, draft.disk_free_pct].every((n) => Number.isFinite(n) && n >= 1));

	function set(s: AlertSettings) {
		saved = s;
		draft = draftOf(s);
	}

	onMount(() => {
		suivi.loadThresholds().then(set, (e) => (error = e instanceof Error ? e.message : String(e)));
	});

	async function save() {
		if (!draft) return;
		saving = true;
		error = null;
		try {
			set(await suivi.saveThresholds($state.snapshot(draft)));
			toast.success(t('suivi.thresholds.saved'));
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			saving = false;
		}
	}
</script>

<div class="stack">
	{#if error}<Alert kind="error">{error}</Alert>{/if}
	{#if draft && saved}
		<p class="dim">{t('suivi.thresholds.subtitle')}. <Button size="sm" variant="ghost" onclick={() => ongoto('discord')}>{t('suivi.thresholds.discord')}</Button></p>
		<div class="grid-2">
			<Panel title={t('suivi.thresholds.ups')} icon={Gauge}>
				<div class="stack">
					<Toggle bind:checked={draft.ups_enabled} label={t('suivi.thresholds.ups')} description={t('suivi.thresholds.upsDesc')} disabled={!canManage} />
					<div class="fields">
						<NumberInput bind:value={draft.ups_min} label={t('suivi.thresholds.upsMin')} unit="UPS" min={1} max={60} width="100%" disabled={!canManage || !draft.ups_enabled} />
						<NumberInput bind:value={draft.ups_minutes} label={t('suivi.thresholds.upsMinutes')} unit={t('parametres-comptes.settings.units.min')} min={1} max={120} width="100%" disabled={!canManage || !draft.ups_enabled} />
					</div>
					<p class="dim small">{t('suivi.thresholds.upsNote')}</p>
				</div>
			</Panel>
			<Panel title={t('suivi.thresholds.disk')} icon={HardDrive}>
				<div class="stack">
					<Toggle bind:checked={draft.disk_enabled} label={t('suivi.thresholds.disk')} description={t('suivi.thresholds.diskDesc')} disabled={!canManage} />
					<div class="fields">
						<NumberInput bind:value={draft.disk_free_pct} label={t('suivi.thresholds.diskPct')} unit="%" min={1} max={50} width="100%" disabled={!canManage || !draft.disk_enabled} />
					</div>
				</div>
			</Panel>
		</div>
		{#if canManage}
			<SaveBar dirty={!same(draft, saved)} {saving} blocked={!valid} onsave={save} onreset={() => saved && set(saved)} />
		{/if}
	{:else if !error}
		<Spinner label={t('common.ui.loading')} />
	{/if}
</div>

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
		gap: var(--sp-4);
	}

	.small {
		font-size: var(--fs-sm);
	}
</style>
