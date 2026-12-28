<!-- Joueurs : petit classement par temps de jeu, connexions ou morts ; un clic ouvre la fiche. -->
<script lang="ts">
	import { Trophy } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatDuration, formatRelative, t } from '#lib/i18n/index.ts';
	import type { KnownPlayer } from '#lib/mock/types.ts';
	import { Badge, EmptyState, Segmented, Table } from '#lib/ui/index.ts';
	import type { Column } from '#lib/ui/types.ts';
	import { players } from './players.svelte.ts';

	interface Props {
		onopen: (username: string) => void;
	}

	let { onopen }: Props = $props();

	type Key = 'playtime' | 'sessions' | 'deaths';
	let by = $state<Key>('playtime');

	const score = (p: KnownPlayer, key: Key) => (key === 'playtime' ? p.playTimeS : key === 'sessions' ? p.sessions : (p.deaths ?? 0));
	const rows = $derived([...players.known].sort((a, b) => score(b, by) - score(a, by) || a.username.localeCompare(b.username)));
	/** Rang partagé en cas d'égalité. */
	const rank = (p: KnownPlayer) => 1 + rows.filter((o) => score(o, by) > score(p, by)).length;

	const columns = $derived<Column<KnownPlayer>[]>([
		{ key: 'rank', label: t('suivi.ranking.rank'), value: (p) => String(rank(p)), width: '64px' },
		{ key: 'username', label: t('common.fields.player'), cell: name },
		{ key: 'playTimeS', label: t('suivi.ranking.playtime'), value: (p) => formatDuration(p.playTimeS), align: 'right' },
		{ key: 'sessions', label: t('suivi.ranking.sessions'), align: 'right' },
		{ key: 'deaths', label: t('suivi.ranking.deaths'), value: (p) => String(p.deaths ?? 0), align: 'right' },
		{ key: 'seen', label: t('suivi.ranking.lastSeen'), cell: seen, align: 'right', hideOnNarrow: true }
	]);
</script>

{#snippet name(p: KnownPlayer)}<strong>{p.username}</strong>{/snippet}
{#snippet seen(p: KnownPlayer)}
	{#if players.isOnline(p.username)}<Badge status="ok" dot>{t('common.status.online')}</Badge>{:else}{formatRelative(p.lastSeen, clock.now)}{/if}
{/snippet}

<div class="tab">
	<Segmented
		label={t('suivi.ranking.by')}
		size="sm"
		bind:value={by}
		options={[
			{ value: 'playtime' as Key, label: t('suivi.ranking.playtime') },
			{ value: 'sessions' as Key, label: t('suivi.ranking.sessions') },
			{ value: 'deaths' as Key, label: t('suivi.ranking.deaths') }
		]}
	/>
	<Table {columns} {rows} rowKey={(p) => p.username} selectable selected={null} onselect={(p) => onopen(p.username)} maxHeight="520px" caption={t('suivi.ranking.tab')}>
		{#snippet empty()}<EmptyState compact icon={Trophy} title={t('suivi.ranking.empty')} />{/snippet}
	</Table>
	<p class="dim small">{t('suivi.ranking.note')}</p>
</div>

<style>
	.tab {
		display: grid;
		gap: var(--sp-3);
		padding: var(--sp-3);
	}

	.small {
		font-size: var(--fs-sm);
	}
</style>
