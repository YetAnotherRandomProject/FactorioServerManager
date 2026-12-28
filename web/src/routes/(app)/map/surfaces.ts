/** Noms et regroupement des surfaces de la carte (une partie moddée peut en compter des centaines). */
import type { MapSurface } from '#lib/mock/map.svelte.ts';

/** `auto` : même icône en tête, sinon même premier mot. */
export type GroupRule = 'auto' | 'name' | 'icon' | 'none';
export const GROUP_RULES: GroupRule[] = ['auto', 'name', 'icon', 'none'];

export interface NameIcon {
	/** Clé de l'image : « item/iron-plate ». */
	key: string;
	name: string;
}

export interface ParsedName {
	/** Icônes du nom, dans l'ordre. */
	icons: NameIcon[];
	text: string;
}

export interface SurfaceItem extends ParsedName {
	surface: MapSurface;
	label: string;
}

export interface SurfaceGroup {
	key: string;
	/** Rien pour les surfaces sans groupe. */
	label: string | null;
	icon: NameIcon | null;
	items: SurfaceItem[];
}

export const readable = (id: string) => id.replaceAll(/[-_]+/g, ' ').trim();
const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Sépare les icônes du texte ; les balises de couleur et de police sont retirées. */
export function parseName(name: string): ParsedName {
	const icons: NameIcon[] = [];
	const text = name
		.replaceAll(/\[\/?(?:color|font)(?:=[^\]]*)?\]/g, '')
		// [item=iron-plate,quality=rare], [img=item/iron-plate], [virtual-signal=signal-A]…
		.replaceAll(/\[(img|[a-z-]+)=([^\],]+)[^\]]*\]/g, (_, kind: string, value: string) => {
			const key = kind === 'img' ? value.replace(/^([a-z-]+)[/.]/, '$1/') : `${kind}/${value}`;
			icons.push({ key, name: key.slice(key.indexOf('/') + 1) });
			return ' ';
		})
		.replaceAll(/\s+/g, ' ')
		.trim();
	return { icons, text };
}

export function toItem(surface: MapSurface): SurfaceItem {
	if (surface.kind !== 'platform') {
		const label = capital(readable(surface.name)) || surface.name;
		return { surface, icons: [], text: label, label };
	}
	const parsed = parseName(surface.name);
	return { surface, ...parsed, label: parsed.text || parsed.icons.map((i) => capital(readable(i.name))).join(' ') || surface.name };
}

/** Premier mot du nom, sans numéro : « Cargo-12 », « 3. Cargo » et « cargo nord » → « Cargo ». */
export function firstWord(text: string): string | null {
	return text.match(/\p{L}[\p{L}\p{M}'’]*/u)?.[0] ?? null;
}

/** Groupes d'au moins deux surfaces, par ordre alphabétique ; les autres restent ensemble, à la fin. */
export function groupItems(items: SurfaceItem[], rule: GroupRule): SurfaceGroup[] {
	const groups = new Map<string, SurfaceGroup>();
	const alone: SurfaceItem[] = [];
	for (const item of [...items].sort((a, b) => order.compare(a.label, b.label) || a.surface.id - b.surface.id)) {
		const icon = rule === 'auto' || rule === 'icon' ? item.icons[0] : undefined;
		const word = !icon && (rule === 'auto' || rule === 'name') ? firstWord(item.text) : null;
		const label = icon ? capital(readable(icon.name)) : word;
		if (!label) {
			alone.push(item);
			continue;
		}
		const key = icon ? `icon:${icon.name}` : `name:${label.normalize('NFD').replaceAll(/\p{M}/gu, '').toLowerCase()}`;
		const group = groups.get(key) ?? { key, label: capital(label), icon: icon ?? null, items: [] };
		group.items.push(item);
		groups.set(key, group);
	}
	const kept: SurfaceGroup[] = [];
	for (const group of groups.values()) {
		if (group.items.length > 1) kept.push(group);
		else alone.push(...group.items);
	}
	kept.sort((a, b) => order.compare(a.label ?? '', b.label ?? ''));
	alone.sort((a, b) => order.compare(a.label, b.label));
	if (alone.length) kept.push({ key: 'alone', label: null, icon: null, items: alone });
	return kept;
}

/** Planètes d'abord, puis les surfaces créées par des mods, regroupées par nom. */
export function planetGroups(items: SurfaceItem[]): SurfaceGroup[] {
	const planets = items.filter((i) => i.surface.kind === 'planet').sort((a, b) => a.surface.id - b.surface.id);
	const others = groupItems(items.filter((i) => i.surface.kind === 'other'), 'name');
	return [...(planets.length ? [{ key: 'planets', label: null, icon: null, items: planets }] : []), ...others.map((g) => ({ ...g, key: `other:${g.key}` }))];
}

/** Recherche sans accents ni casse, dans le texte et les icônes. */
export function matches(item: SurfaceItem, query: string): boolean {
	const plain = (s: string) => s.normalize('NFD').replaceAll(/\p{M}/gu, '').toLowerCase();
	const hay = plain(`${item.label} ${item.surface.name} ${item.icons.map((i) => readable(i.name)).join(' ')}`);
	return plain(query).split(/\s+/).every((w) => hay.includes(w));
}
