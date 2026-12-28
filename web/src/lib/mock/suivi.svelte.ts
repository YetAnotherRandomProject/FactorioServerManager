/**
 * Suivi du serveur : alertes de performances, versions du jeu refusées, analyse des performances
 * d'une save et copies hors du serveur. Maquette : données fictives ; `live.svelte.ts` remplace
 * les méthodes par des appels à l'API.
 */
import { latency } from './util.ts';

export type ServerAlert =
	| { kind: 'ups_low'; at: number; ups: number }
	| { kind: 'disk_low'; at: number; free: number; total: number }
	| { kind: 'remote_failed'; at: number; saves: string[]; error: string };

/** Nouvelle version du jeu refusée pour une save : ses mods ne s'y chargent pas. */
export interface BlockedUpgrade {
	version: string;
	/** Version gardée. */
	from: string;
	text: string;
	culprits: string[];
	at: number;
}

export interface AlertSettings {
	ups_enabled: boolean;
	ups_min: number;
	ups_minutes: number;
	disk_enabled: boolean;
	disk_free_pct: number;
}

export interface BenchPart {
	id: string;
	/** Millisecondes par mise à jour. */
	ms: number;
}

export interface BenchReport {
	at: number;
	game: string;
	file: string;
	file_at: number;
	ticks: number;
	avg_ms: number;
	max_ms: number;
	groups: BenchPart[];
	details: BenchPart[];
	/** Mods ajoutés depuis la copie analysée : leurs scripts ne sont pas mesurés. */
	unmeasured?: string[];
}

export interface BenchStatus {
	running: boolean;
	message: string;
	error: string | null;
	report: BenchReport | null;
}

export interface RemoteSettings {
	enabled: boolean;
	kind: 's3' | 'sftp';
	every_h: number;
	keep: number;
	/** `secret_key` : vide pour garder celle déjà enregistrée. */
	s3: { endpoint: string; region: string; bucket: string; prefix: string; access_key: string; secret_key: string };
	sftp: { host: string; port: number; user: string; path: string };
}

export interface RemoteSave {
	id: string;
	name: string;
	at: number;
	file: string;
	size: number;
	error: string | null;
}

export interface RemoteState {
	settings: RemoteSettings;
	secretSet: boolean;
	publicKey: string | null;
	running: boolean;
	saves: RemoteSave[];
}

const demoRemote: RemoteState = {
	settings: {
		enabled: false,
		kind: 's3',
		every_h: 24,
		keep: 14,
		s3: { endpoint: '', region: '', bucket: '', prefix: 'factorio', access_key: '', secret_key: '' },
		sftp: { host: '', port: 22, user: '', path: 'factorio' }
	},
	secretSet: false,
	publicKey: null,
	running: false,
	saves: []
};

class Suivi {
	/** Alertes en cours relevées par le serveur. */
	alerts = $state<ServerAlert[]>([]);
	/** Versions refusées, par id de save. */
	blocked = $state<Record<string, BlockedUpgrade>>({});

	#thresholds: AlertSettings = { ups_enabled: true, ups_min: 45, ups_minutes: 5, disk_enabled: true, disk_free_pct: 10 };
	#remote = structuredClone(demoRemote);
	#bench: Record<string, { started: number; report: BenchReport }> = {};

	/** `retry` : refaire le test ; `force` : accepter la version malgré l'échec. */
	async decideUpgrade(saveId: string, _action: 'retry' | 'force'): Promise<void> {
		await latency();
		delete this.blocked[saveId];
	}

	async loadThresholds(): Promise<AlertSettings> {
		await latency();
		return { ...this.#thresholds };
	}

	async saveThresholds(s: AlertSettings): Promise<AlertSettings> {
		await latency();
		this.#thresholds = { ...s };
		return { ...s };
	}

	async startBench(saveId: string): Promise<void> {
		await latency();
		const groups = [
			{ id: 'robots', ms: 5.12 },
			{ id: 'machines', ms: 2.94 },
			{ id: 'inserters', ms: 2.41 },
			{ id: 'networks', ms: 1.63 },
			{ id: 'scripts', ms: 1.2 },
			{ id: 'enemies', ms: 0.74 },
			{ id: 'belts', ms: 0.58 },
			{ id: 'trains', ms: 0.31 },
			{ id: 'other', ms: 0.42 }
		];
		const details = [
			{ id: 'LogisticRobot', ms: 3.4 },
			{ id: 'AssemblingMachine', ms: 2.51 },
			{ id: 'Inserter', ms: 2.41 },
			{ id: 'logisticManagerUpdate', ms: 1.38 },
			{ id: 'scriptUpdate', ms: 1.2 }
		];
		const at = Date.now() / 1000;
		this.#bench[saveId] = { started: Date.now(), report: { at: at + 4, game: '2.1.25', file: '_autosave2.zip', file_at: at - 180, ticks: 1200, avg_ms: 15.35, max_ms: 31.8, groups, details } };
	}

	async benchStatus(saveId: string): Promise<BenchStatus> {
		const b = this.#bench[saveId];
		const running = !!b && Date.now() - b.started < 4000;
		return { running, message: '', error: null, report: b && !running ? b.report : null };
	}

	async loadRemote(): Promise<RemoteState> {
		await latency();
		return structuredClone(this.#remote);
	}

	async saveRemote(s: RemoteSettings): Promise<RemoteState> {
		await latency();
		if (s.s3.secret_key) this.#remote.secretSet = true;
		this.#remote.settings = { ...structuredClone(s), s3: { ...s.s3, secret_key: '' } };
		return structuredClone(this.#remote);
	}

	/** Écrit, relit et supprime un petit fichier ; lève une erreur lisible en cas d'échec. */
	async testRemote(_s: RemoteSettings): Promise<void> {
		await latency(600, 1200);
	}

	/** Crée la clé SSH du manager si besoin ; renvoie sa partie publique. */
	async remoteKey(): Promise<string> {
		await latency();
		return (this.#remote.publicKey = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDemoDemoDemoDemoDemoDemoDemoDemoDemoDemoDemo factorio-server-manager');
	}

	async runRemote(): Promise<void> {
		await latency();
	}
}

export const suivi = new Suivi();
