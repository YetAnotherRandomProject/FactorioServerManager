<!-- Icône citée dans le nom d'une surface ; en texte quand son image est introuvable. -->
<script lang="ts">
	import { readable, type NameIcon } from './surfaces.ts';

	interface Props {
		icon: NameIcon;
		/** Adresse de l'image d'une icône, si le serveur l'a trouvée. */
		url: (key: string) => string | null;
	}

	let { icon, url }: Props = $props();

	const src = $derived(url(icon.key));
	let failed = $state<string | null>(null);
</script>

{#if src && failed !== src}
	<img {src} alt={readable(icon.name)} title={readable(icon.name)} width="20" height="20" loading="lazy" decoding="async" onerror={() => (failed = src)} />
{:else}
	<span class="chip">{readable(icon.name)}</span>
{/if}

<style>
	img {
		display: inline-block;
		flex: none;
		vertical-align: middle;
		width: 20px;
		height: 20px;
	}

	.chip {
		flex: none;
		display: inline-block;
		vertical-align: middle;
		margin-right: 4px;
		max-width: 110px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		padding: 0 6px;
		border: 1px solid currentcolor;
		font-size: var(--fs-xs);
		font-weight: 400;
	}
</style>
