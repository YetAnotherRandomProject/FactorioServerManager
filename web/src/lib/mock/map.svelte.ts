/**
 * Fond de carte d'une save, dessiné par le serveur depuis une copie. Maquette : terrain fictif
 * peint dans le navigateur ; `live.svelte.ts` remplace les méthodes par des appels à l'API.
 */
import { latency } from './util.ts';

/** Côté d'une image, en pixels ; à l'échelle `n`, un pixel couvre 2ⁿ cases. */
export const TILE_SIDE = 256;

export interface MapSurface {
	id: number;
	name: string;
	kind: 'planet' | 'platform' | 'other';
	/** Nom affiché en jeu, par langue ; absent : seul le nom technique est connu. */
	labels?: Record<string, string>;
	/** Titre du mod qui a créé la surface, s'il est connu. */
	origin?: string;
	truncated: boolean;
	/** x0, y0, x1, y1, en cases. */
	bounds: [number, number, number, number];
	/** Images par échelle : « x_y » → empreinte du contenu. */
	levels: Record<string, string>[];
}

export interface SaveMap {
	at: number;
	game: string;
	file: string;
	file_at: number;
	took: number;
	surfaces: MapSurface[];
	/** Icônes citées dans les noms : « item/iron-plate » → empreinte de l'image. */
	icons: Record<string, string>;
	/** Images du jeu manquantes : « account » (compte factorio.com à relier), « offline » (panne ou refus), ou rien. */
	icons_issue: string;
}

export interface MapStatus {
	running: boolean;
	progress: number | null;
	message: string;
	error: string | null;
	map: SaveMap | null;
	/** Redessinée en fond, même page fermée. */
	background: boolean;
}

const PALETTES: Record<number, [number, string][]> = {
	1: [[0.34, '#26404a'], [0.4, '#33535f'], [0.55, '#39330c'], [0.72, '#46341f'], [1, '#5e4225']],
	2: [[0.38, '#ff8d3a'], [0.45, '#96341a'], [0.7, '#2f2f2f'], [1, '#3a3734']]
};

const DEMO_LABS = ['margaux', 'theo', 'lucie'];
const DEMO_SHIPS = ['Science 1', 'Science 2', 'Science 3', 'Cargo Vulcanus', 'Cargo Gleba', '[item=calcite] Calcite nord', '[item=calcite] Calcite sud', '[item=tungsten-plate] Retour', 'Éclaireur'];

/** Bruit doux et répétable. */
function noise(x: number, y: number, seed: number): number {
	const at = (i: number, j: number) => {
		const s = Math.sin(i * 127.1 + j * 311.7 + seed * 74.7) * 43758.5453;
		return s - Math.floor(s);
	};
	let sum = 0;
	for (const [size, weight] of [[96, 0.6], [32, 0.28], [9, 0.12]] as const) {
		const [u, v] = [x / size, y / size];
		const [i, j] = [Math.floor(u), Math.floor(v)];
		const [a, b] = [u - i, v - j].map((d) => d * d * (3 - 2 * d)) as [number, number];
		const top = at(i, j) * (1 - a) + at(i + 1, j) * a;
		const bottom = at(i, j + 1) * (1 - a) + at(i + 1, j + 1) * a;
		sum += (top * (1 - b) + bottom * b) * weight;
	}
	return sum;
}

function demoSurface(id: number, name: string, kind: MapSurface['kind'], half: number): MapSurface {
	const n = Math.ceil(half / TILE_SIDE);
	const level: Record<string, string> = {};
	for (let y = -n; y < n; y++) for (let x = -n; x < n; x++) level[`${x}_${y}`] = 'demo';
	return { id, name, kind, truncated: false, bounds: [-half, -half, half, half], levels: [level] };
}

class WorldMap {
	#painted = new Map<string, string>();
	#at = Date.now() / 1000 - 260;
	#background = true;

	async status(_saveId: string): Promise<MapStatus> {
		const surfaces = [demoSurface(1, 'nauvis', 'planet', 512), demoSurface(2, 'vulcanus', 'planet', 256), ...DEMO_SHIPS.map((name, i) => demoSurface(10 + i, name, 'platform', 64)), ...DEMO_LABS.map((name, i) => ({ ...demoSurface(30 + i, `bpsb-lab-p-${name}`, 'other', 64), labels: { en: name }, origin: 'Blueprint Sandboxes' })), demoSurface(40, 'factory-floor-1', 'other', 64), demoSurface(41, 'factory-floor-2', 'other', 64)];
		const map: SaveMap = { at: this.#at, game: '2.1.25', file: '_autosave2.zip', file_at: this.#at - 40, took: 12, surfaces, icons: {}, icons_issue: '' };
		return { running: false, progress: null, message: '', error: null, map, background: this.#background };
	}

	/** `auto` : laissé à l'appréciation du serveur (carte assez récente : rien à faire). */
	async draw(_saveId: string, auto: boolean): Promise<void> {
		if (auto) return;
		await latency();
		this.#at = Date.now() / 1000;
	}

	async setBackground(_saveId: string, on: boolean): Promise<void> {
		await latency();
		this.#background = on;
	}

	/** Adresse de l'image d'une icône ; rien si le serveur ne l'a pas trouvée (toujours, en maquette). */
	iconUrl(_saveId: string, _map: SaveMap, _key: string): string | null {
		return null;
	}

	tileUrl(_saveId: string, s: MapSurface, _level: number, tile: string): string {
		const key = `${s.id}/${tile}`;
		const known = this.#painted.get(key);
		if (known) return known;
		const canvas = document.createElement('canvas');
		canvas.width = canvas.height = TILE_SIDE;
		const g = canvas.getContext('2d');
		if (!g) return '';
		const [tx, ty] = tile.split('_').map(Number) as [number, number];
		const [x0, y0, x1, y1] = s.bounds;
		for (let py = 0; py < TILE_SIDE; py += 2) {
			for (let px = 0; px < TILE_SIDE; px += 2) {
				const [x, y] = [tx * TILE_SIDE + px, ty * TILE_SIDE + py];
				if (x < x0 || y < y0 || x >= x1 || y >= y1) continue;
				const [bx, by] = [Math.abs(x), Math.abs(y)];
				const v = noise(x, y, s.id);
				g.fillStyle =
					s.kind === 'platform'
						? bx < 14 && by < 34 ? (by % 8 < 2 ? '#006091' : '#4e6470') : '#000000'
						: bx < 70 && by < 26 ? (by % 8 < 2 ? '#cca047' : bx % 12 < 8 ? '#006091' : '#46341f')
						: ((PALETTES[s.id] ?? PALETTES[1])?.find(([max]) => v < max)?.[1] ?? '#46341f');
				g.fillRect(px, py, 2, 2);
			}
		}
		const url = canvas.toDataURL();
		this.#painted.set(key, url);
		return url;
	}
}

export const worldMap = new WorldMap();
