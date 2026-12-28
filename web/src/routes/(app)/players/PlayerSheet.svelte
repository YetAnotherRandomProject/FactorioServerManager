<!-- Fiche d'un joueur : temps de jeu, connexions, morts et leurs causes, dernières connexions. -->
<script lang="ts">
	import { User } from '@lucide/svelte';
	import { clock } from '#lib/clock.svelte.ts';
	import { formatDate, formatDuration, formatRelative, t } from '#lib/i18n/index.ts';
	import { saveById } from '#lib/mock/core.ts';
	import { Badge, KeyValue, Modal, ProgressBar, StatTile } from '#lib/ui/index.ts';
	import { players } from './players.svelte.ts';

	interface Props {
		username: string | null;
	}

	let { username = $bindable(null) }: Props = $props();

	const player = $derived(username ? players.knownPlayer(username) : undefined);
	const online = $derived(!!username && players.isOnline(username));
	const causes = $derived(Object.entries(player?.causes ?? {}).sort((a, b) => b[1] - a[1]));
	const recent = $derived(players.sessions.filter((s) => s.username === username && s.leftAt !== null).sort((a, b) => b.joinedAt - a.joinedAt).slice(0, 10));

	/** Nom interne du responsable (« small-biter ») rendu lisible. */
	function cause(name: string): string {
		if (name === '?') return t('suivi.sheet.unknownCause');
		const s = name.replaceAll('-', ' ');
		return s.charAt(0).toUpperCase() + s.slice(1);
	}
</script>

<Modal bind:open={() => !!username, (v) => !v && (username = null)} title={t('suivi.sheet.title', { player: username ?? '' })} icon={User} size="md">
	{#if player}
		<div class="stack">
			<div class="tiles">
				<StatTile label={t('suivi.ranking.playtime')} value={formatDuration(player.playTimeS)} />
				<StatTile label={t('suivi.ranking.sessions')} value={String(player.sessions)} hint={`${t('suivi.sheet.average')} : ${formatDuration(player.playTimeS / Math.max(1, player.sessions))}`} />
				<StatTile label={t('suivi.ranking.deaths')} value={String(player.deaths ?? 0)} />
			</div>
			<KeyValue
				items={[
					{ label: t('suivi.sheet.firstSeen'), value: formatDate(player.firstSeen) },
					{ label: t('suivi.sheet.lastSeen'), snippet: last }
				]}
				labelWidth="45%"
			/>
			<h3>{t('suivi.sheet.causes')}</h3>
			{#each causes as [name, count] (name)}
				<ProgressBar value={count} max={player.deaths ?? count} label={cause(name)} detail={String(count)} size="sm" />
			{:else}
				<p class="dim">{t('suivi.sheet.noDeath')}</p>
			{/each}
			<h3>{t('suivi.sheet.recent')}</h3>
			{#if recent.length}
				<ul>
					{#each recent as s (s.id)}
						<li>
							<span>{formatDate(s.joinedAt, 'datetime')}</span>
							<span class="dim">{saveById(s.saveId)?.name ?? ''}</span>
							<span>{formatDuration(((s.leftAt ?? s.joinedAt) - s.joinedAt) / 1000)}</span>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="dim">{t('suivi.sheet.noSession')}</p>
			{/if}
		</div>
	{/if}
</Modal>

{#snippet last()}
	{#if online}<Badge status="ok" dot>{t('common.status.online')}</Badge>{:else if player}{formatDate(player.lastSeen)} <span class="dim">· {formatRelative(player.lastSeen, clock.now)}</span>{/if}
{/snippet}

<style>
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
		gap: var(--sp-3);
	}

	h3 {
		margin: 0;
		font-size: var(--fs-md);
	}

	ul {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: var(--sp-2);
	}

	li {
		display: grid;
		grid-template-columns: 1.2fr 1fr auto;
		gap: var(--sp-3);
	}
</style>
