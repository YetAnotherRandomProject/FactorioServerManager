/** Noms et regroupement des surfaces de la carte (une partie moddée peut en compter des centaines). */
import type { MapSurface } from '#lib/mock/map.svelte.ts';

export type SurfaceTab = 'planets' | 'ships' | 'others';

/** `auto` : même icône en tête, sinon même premier mot. */
export type GroupRule = 'auto' | 'name' | 'icon' | 'none';
export const GROUP_RULES: GroupRule[] = ['auto', 'name', 'icon', 'none'];

export interface NameIcon {
	/** Clé de l'image : « item/iron-plate ». */
	key: string;
	name: string;
}

export interface ParsedName {
	/** Le nom tel qu'en jeu : textes et icônes, dans l'ordre. */
	parts: (string | NameIcon)[];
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

/** Découpe un nom en textes et icônes ; les balises de couleur et de police sont retirées. */
export function parseName(name: string): ParsedName {
	const parts: ParsedName['parts'] = [];
	const add = (text: string) => {
		if (text) parts.push(text);
	};
	const plain = name.replaceAll(/\[\/?(?:color|font)(?:=[^\]]*)?\]/g, '').replaceAll(/\s+/g, ' ').trim();
	let at = 0;
	// [item=iron-plate,quality=rare], [img=item/iron-plate], [img=image-libre], [virtual-signal=signal-A]…
	for (const m of plain.matchAll(/\[([a-z-]+)=([^\],]+)[^\]]*\]/g)) {
		add(plain.slice(at, m.index));
		at = m.index + m[0].length;
		const [, kind = '', value = ''] = m;
		const path = value.match(/^([a-z-]+)[/.](.+)$/);
		const key = kind !== 'img' ? `${kind}/${value}` : path ? `${path[1]}/${path[2]}` : `sprite/${value}`;
		parts.push({ key, name: key.slice(key.indexOf('/') + 1) });
	}
	add(plain.slice(at));
	const icons = parts.filter((p) => typeof p !== 'string');
	const text = parts.map((p) => (typeof p === 'string' ? p : ' ')).join('').replaceAll(/\s+/g, ' ').trim();
	return { parts, icons, text };
}

export function toItem(surface: MapSurface, locale: string): SurfaceItem {
	const shown = surface.kind === 'platform' ? surface.name : (surface.labels?.[locale] ?? surface.labels?.en);
	if (!shown) {
		const label = capital(readable(surface.name)) || surface.name;
		return { surface, parts: [label], icons: [], text: label, label };
	}
	const parsed = parseName(shown);
	return { surface, ...parsed, label: parsed.text || parsed.icons.map((i) => capital(readable(i.name))).join(' ') || surface.name };
}

/** Premier mot du nom, sans numéro final : « Cargo-12 », « 3. Cargo » et « cargo nord » → « Cargo » ; « - A2P - » → « A2P ». */
export function firstWord(text: string): string | null {
	return text.match(/\p{L}(?:[\p{L}\p{M}'’]|\d+(?=\p{L}))*/u)?.[0] ?? null;
}

/** Groupes d'au moins deux surfaces, par ordre alphabétique ; les autres restent ensemble, à la fin. */
export function groupItems(items: SurfaceItem[], rule: GroupRule): SurfaceGroup[] {
	const groups = new Map<string, SurfaceGroup>();
	const alone: SurfaceItem[] = [];
	for (const item of [...items].sort((a, b) => order.compare(a.label, b.label) || a.surface.id - b.surface.id)) {
		const lead = item.parts[0];
		const icon = rule === 'icon' ? item.icons[0] : rule === 'auto' && typeof lead === 'object' ? lead : undefined;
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

export function planetGroups(items: SurfaceItem[]): SurfaceGroup[] {
	return items.length ? [{ key: 'planets', label: null, icon: null, items: [...items].sort((a, b) => a.surface.id - b.surface.id) }] : [];
}

/** Surfaces des mods : par mod d'origine, puis par nom quand il est inconnu. */
export function otherGroups(items: SurfaceItem[]): SurfaceGroup[] {
	const byName = (a: SurfaceItem, b: SurfaceItem) => order.compare(a.label, b.label) || a.surface.id - b.surface.id;
	const mods = [...new Set(items.flatMap((i) => i.surface.origin ?? []))].sort(order.compare);
	const known = mods.map((mod) => ({ key: `mod:${mod}`, label: mod, icon: null, items: items.filter((i) => i.surface.origin === mod).sort(byName) }));
	return [...known, ...groupItems(items.filter((i) => !i.surface.origin), 'name')];
}

/** Recherche sans accents ni casse, dans le texte et les icônes. */
export function matches(item: SurfaceItem, query: string): boolean {
	const plain = (s: string) => s.normalize('NFD').replaceAll(/\p{M}/gu, '').toLowerCase();
	const hay = plain(`${item.label} ${item.surface.name} ${item.surface.origin ?? ''} ${item.icons.map((i) => readable(i.name)).join(' ')}`);
	return plain(query).split(/\s+/).every((w) => hay.includes(w));
}
