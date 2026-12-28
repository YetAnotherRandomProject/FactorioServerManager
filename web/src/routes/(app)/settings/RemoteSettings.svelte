<!-- Onglet « Copies externes » : envoi des saves vers un stockage S3 ou un serveur SFTP. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { CloudUpload, KeyRound, PlugZap, Server } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatBytes, formatRelative, t } from '#lib/i18n/index.ts';
	import { session } from '#lib/mock/session.svelte.ts';
	import { suivi, type RemoteSave, type RemoteSettings, type RemoteState } from '#lib/mock/suivi.svelte.ts';
	import { Alert, Badge, Button, CodeBlock, NumberInput, Panel, Segmented, Spinner, Table, TextInput, Toggle, toast } from '#lib/ui/index.ts';
	import type { Column } from '#lib/ui/types.ts';
	import SaveBar from './SaveBar.svelte';
	import { draftOf, same } from './settings.svelte.ts';

	const canManage = $derived(session.can('settings.manage'));
	let remote = $state<RemoteState | null>(null);
	let draft = $state<RemoteSettings | null>(null);
	let busy = $state<'save' | 'test' | 'key' | 'run' | null>(null);
	let error = $state<{ title?: string; text: string } | null>(null);

	const dirty = $derived(!!draft && !!remote && !same(draft, remote.settings));
	const kinds = $derived([
		{ value: 's3' as const, label: t('suivi.remote.s3') },
		{ value: 'sftp' as const, label: t('suivi.remote.sftp') }
	]);
	const columns = $derived<Column<RemoteSave>[]>([
		{ key: 'name', label: t('common.fields.save') },
		{ key: 'state', label: t('suivi.remote.state'), cell: stateCell },
		{ key: 'size', label: t('common.fields.size'), value: (s) => (s.at ? formatBytes(s.size) : '—'), align: 'right' }
	]);

	const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

	function set(s: RemoteState) {
		remote = s;
		draft = draftOf(s.settings);
	}

	/** Actualise l'état des envois sans toucher au brouillon. */
	async function refresh() {
		if (busy) return;
		try {
			const s = await suivi.loadRemote();
			if (!busy) remote = s;
		} catch {
			// Coupure passagère : l'état affiché reste le dernier connu.
		}
	}

	onMount(() => {
		suivi.loadRemote().then(set, (e) => (error = { title: t('suivi.remote.loadFailed'), text: message(e) }));
		const timer = setInterval(() => remote && void refresh(), 5000);
		return () => clearInterval(timer);
	});

	async function act(what: NonNullable<typeof busy>, f: () => Promise<void>, title?: string) {
		busy = what;
		error = null;
		try {
			await f();
		} catch (e) {
			error = { title, text: message(e) };
		} finally {
			busy = null;
		}
	}

	const snapshot = () => $state.snapshot(draft) as RemoteSettings;
	const save = () =>
		act('save', async () => {
			set(await suivi.saveRemote(snapshot()));
			toast.success(t('suivi.remote.saved'));
		});
	const test = () =>
		act(
			'test',
			async () => {
				await suivi.testRemote(snapshot());
				toast.success(t('suivi.remote.testOk'));
			},
			t('suivi.remote.testFailed')
		);
	const createKey = () =>
		act('key', async () => {
			const key = await suivi.remoteKey();
			if (remote) remote.publicKey = key;
		});
	const run = () =>
		act('run', async () => {
			await suivi.runRemote();
			if (remote) remote.running = true;
			toast.info(t('suivi.remote.started'));
		});
</script>

{#snippet stateCell(s: RemoteSave)}
	{#if s.error}
		<span class="state"><Badge status="error">{t('common.status.failed')}</Badge> <span class="small">{s.error}</span></span>
	{:else if s.at}
		<Badge status="ok">{formatRelative(s.at * 1000, clock.now)}</Badge>
	{:else}
		<span class="dim">{t('suivi.remote.never')}</span>
	{/if}
{/snippet}

<div class="stack">
	{#if error}<Alert kind="error" title={error.title} dismissible ondismiss={() => (error = null)}>{error.text}</Alert>{/if}
	{#if draft && remote}
		<Panel title={t('suivi.remote.title')} icon={CloudUpload} subtitle={t('suivi.remote.subtitle')}>
			<div class="stack">
				<Toggle bind:checked={draft.enabled} label={t('suivi.remote.enabled')} description={t('suivi.remote.enabledDesc')} disabled={!canManage} />
				<div class="fields">
					<NumberInput bind:value={draft.every_h} label={t('suivi.remote.every')} unit="h" min={1} max={720} width="100%" disabled={!canManage} />
					<NumberInput bind:value={draft.keep} label={t('suivi.remote.keep')} hint={t('suivi.remote.keepHint')} min={1} max={365} width="100%" disabled={!canManage} />
				</div>
			</div>
		</Panel>

		<Panel title={t('suivi.remote.kind')} icon={Server}>
			{#snippet actions()}
				{#if canManage}<Button size="sm" icon={PlugZap} loading={busy === 'test'} disabled={!!busy} onclick={test}>{t('suivi.remote.test')}</Button>{/if}
			{/snippet}
			<div class="stack">
				<Segmented options={kinds} bind:value={draft.kind} label={t('suivi.remote.kind')} />
				{#if draft.kind === 's3'}
					<div class="fields">
						<TextInput bind:value={draft.s3.endpoint} label={t('suivi.remote.endpoint')} hint={t('suivi.remote.endpointHint')} type="url" mono disabled={!canManage} />
						<TextInput bind:value={draft.s3.region} label={t('suivi.remote.region')} hint={t('suivi.remote.regionHint')} mono disabled={!canManage} />
						<TextInput bind:value={draft.s3.bucket} label={t('suivi.remote.bucket')} mono disabled={!canManage} />
						<TextInput bind:value={draft.s3.prefix} label={t('suivi.remote.folder')} mono disabled={!canManage} />
						<TextInput bind:value={draft.s3.access_key} label={t('suivi.remote.accessKey')} mono autocomplete="off" disabled={!canManage} />
						<TextInput
							bind:value={draft.s3.secret_key}
							label={t('suivi.remote.secretKey')}
							type="password"
							autocomplete="new-password"
							hint={remote.secretSet ? t('suivi.remote.secretKept') : undefined}
							disabled={!canManage}
						/>
					</div>
				{:else}
					<div class="fields">
						<TextInput bind:value={draft.sftp.host} label={t('suivi.remote.host')} mono disabled={!canManage} />
						<NumberInput bind:value={draft.sftp.port} label={t('suivi.remote.port')} min={1} max={65535} width="100%" disabled={!canManage} />
						<TextInput bind:value={draft.sftp.user} label={t('suivi.remote.user')} mono autocomplete="off" disabled={!canManage} />
						<TextInput bind:value={draft.sftp.path} label={t('suivi.remote.folder')} mono disabled={!canManage} />
					</div>
					{#if remote.publicKey}
						<p class="small">{t('suivi.remote.keyText')}</p>
						<CodeBlock code={remote.publicKey} title={t('suivi.remote.keyTitle')} />
					{:else if canManage}
						<div><Button size="sm" icon={KeyRound} loading={busy === 'key'} disabled={!!busy} onclick={createKey}>{t('suivi.remote.keyCreate')}</Button></div>
					{/if}
				{/if}
			</div>
		</Panel>

		{#if remote.settings.enabled}
			<Panel title={t('suivi.remote.state')} icon={CloudUpload}>
				{#snippet actions()}
					{#if canManage}<Button size="sm" icon={CloudUpload} loading={busy === 'run' || remote?.running} disabled={!!busy || dirty} onclick={run}>{t(remote?.running ? 'suivi.remote.sending' : 'suivi.remote.run')}</Button>{/if}
				{/snippet}
				<div class="stack">
					<Table {columns} rows={remote.saves} rowKey={(s) => s.id} />
					<p class="dim small">{t('suivi.remote.restore')}</p>
				</div>
			</Panel>
		{/if}

		{#if canManage}
			<SaveBar {dirty} saving={busy === 'save'} onsave={save} onreset={() => remote && set(remote)} />
		{/if}
	{:else if !error}
		<Spinner label={t('common.ui.loading')} />
	{/if}
</div>

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
		gap: var(--sp-4);
		align-items: start;
	}

	.state {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-2);
		overflow-wrap: anywhere;
	}

	.small {
		font-size: var(--fs-sm);
	}
</style>
