/**
 * Problèmes d'une liste de mods et corrections proposées. Avec un vrai serveur, tout vient de
 * `POST /saves/{id}/modcheck/plan` ; sans serveur, `demoPlan` fait un calcul équivalent sur les
 * données de la maquette. Module pur : aucun état réactif, aucun texte d'interface.
 */
import { dependenciesOf, evaluate, versionOption, versionsOf, type DepIssue } from './modpacks-majs.ts';
import type { BuiltinMod, ModFile, PackMod } from './types.ts';

export interface CheckChange {
	name: string;
	version: string;
	enabled: boolean;
}

export interface CheckAction {
	/** `dlc` : à régler sur la save (aucun changement de mods). */
	kind: 'add' | 'enable' | 'set_version' | 'disable' | 'dlc';
	name: string;
	version: string;
	/** Autres mods désactivés avec celui-ci, parce qu'ils en dépendent. */
	also: string[];
	/** Appliquée par « Tout corriger » sans demander. */
	auto: boolean;
	changes: CheckChange[];
}

export type CheckIssueKind =
	| 'missing'
	| 'disabled'
	| 'version'
	| 'conflict'
	| 'found_conflict'
	| 'dlc_required'
	| 'dlc_conflict'
	| 'factorio'
	| 'game'
	| 'unavailable';

export interface CheckIssue {
	kind: CheckIssueKind;
	mod: string;
	dep: string;
	requirement: string;
	found: string;
	/** Absent de la liste enregistrée. */
	is_new: boolean;
	actions: CheckAction[];
}

export interface CheckPlan {
	issues: CheckIssue[];
	/** Changements à faire dans la liste envoyée (ajout avec dépendances, « Tout corriger »). */
	changes: CheckChange[];
	/** Dépendances optionnelles du mod à ajouter. */
	optional: { name: string; version: string; recommended: boolean }[];
	/** Mods non vérifiés : portail injoignable. */
	unknown: string[];
	offline: boolean;
}

export interface CheckOptions {
	add?: { name: string; version: string };
	optional?: string[];
	fix?: boolean;
}

/** Résultat d'un test de chargement. */
export interface TestReport {
	ok: boolean;
	text: string;
	/** Mods cités par l'erreur, le plus probablement fautif en premier. */
	culprits: { name: string; version: string }[];
	game: string;
	at: number;
	seconds: number;
	search?: 'partner' | 'alone' | 'unknown' | 'cancelled' | null;
	pair: string[];
	/** Images et sons cités par des mods qui ne les fournissent pas (30 au plus). */
	missing?: { file: string; count: number; protos: string[] }[];
	missing_total?: number;
}

export interface TestStatus {
	running: boolean;
	progress: number | null;
	message: string;
	error: string | null;
	report: TestReport | null;
}

/** Les deux mods d'un conflit sont concernés ; sinon, seulement celui qui déclare l'exigence. */
export function concerns(issue: CheckIssue, name: string): boolean {
	return issue.mod === name || ((issue.kind === 'conflict' || issue.kind === 'found_conflict') && issue.dep === name);
}

/** Un conflit trouvé par un test n'est qu'un avertissement : seul l'admin peut trancher. */
export function blocks(issue: CheckIssue): boolean {
	return issue.is_new && issue.kind !== 'found_conflict';
}

/** Identifie le contenu d'une liste (sans l'ordre ni l'épinglage). */
export function listKey(mods: readonly PackMod[]): string {
	return mods
		.map((m) => `${m.name}@${m.version}${m.enabled ? '' : '!'}`)
		.sort()
		.join('|');
}

/* ------------------------------------------------------------------ calcul de la maquette */

const KINDS: Record<Exclude<DepIssue['kind'], 'optionalDlc'>, CheckIssueKind> = {
	missing: 'missing',
	version: 'version',
	disabled: 'disabled',
	conflict: 'conflict',
	conflictDlc: 'dlc_conflict',
	requiredDlc: 'dlc_required'
};

function applyTo(mods: readonly PackMod[], changes: readonly CheckChange[]): PackMod[] {
	const out = mods.map((m) => ({ ...m }));
	for (const c of changes) {
		const m = out.find((x) => x.name === c.name);
		if (m) Object.assign(m, { version: c.version, enabled: c.enabled });
		else out.push({ name: c.name, version: c.version, sha1: null, enabled: c.enabled, pinned: false });
	}
	return out;
}

/** `contexts` : DLC actifs de chaque save qui utilise la liste. */
export function demoPlan(
	mods: readonly PackMod[],
	saved: readonly PackMod[],
	contexts: readonly (readonly BuiltinMod[])[],
	options: CheckOptions,
	extraFiles: readonly ModFile[]
): CheckPlan {
	const disable = (list: readonly PackMod[], name: string): CheckAction => {
		const also = new Set<string>();
		const stack = [name];
		for (let n = stack.pop(); n !== undefined; n = stack.pop()) {
			for (const m of list.filter((x) => x.enabled && x.name !== name && !also.has(x.name))) {
				if (dependenciesOf(m, extraFiles).some((d) => d.name === n && (d.kind === 'required' || d.kind === 'noOrder'))) {
					also.add(m.name);
					stack.push(m.name);
				}
			}
		}
		const changes = [name, ...also].flatMap((n) => list.filter((m) => m.name === n).map((m) => ({ name: n, version: m.version, enabled: false })));
		return { kind: 'disable', name, version: changes[0]?.version ?? '', also: [...also], auto: false, changes };
	};

	const analyse = (list: readonly PackMod[]): CheckIssue[] => {
		const out: CheckIssue[] = [];
		const seen = new Set<string>();
		for (const i of (contexts.length ? contexts : [[]]).flatMap((b) => evaluate(list, b, extraFiles))) {
			if (i.kind === 'optionalDlc') continue;
			const pair = i.kind === 'conflict' ? [i.mod, i.dep].sort() : [i.mod, i.dep];
			const key = `${i.kind}|${pair.join('|')}`;
			if (seen.has(key)) continue;
			seen.add(key);
			const target = list.find((m) => m.name === i.dep);
			const actions: CheckAction[] = [];
			const change = (kind: CheckAction['kind'], version: string, auto: boolean) =>
				actions.push({ kind, name: i.dep, version, also: [], auto, changes: [{ name: i.dep, version, enabled: true }] });
			if (i.kind === 'missing' && i.fix) change('add', i.fix.version, true);
			if (i.kind === 'version' && i.fix) change('set_version', i.fix.version, !target?.pinned);
			if (i.kind === 'disabled' && target) change('enable', target.version, true);
			if (i.kind === 'requiredDlc' || i.kind === 'conflictDlc') actions.push({ kind: 'dlc', name: i.dep, version: '', also: [], auto: false, changes: [] });
			actions.push(disable(list, i.mod));
			if (i.kind === 'conflict') actions.push(disable(list, i.dep));
			out.push({ kind: KINDS[i.kind], mod: i.mod, dep: i.dep, requirement: i.requirement, found: i.found ?? '', is_new: false, actions });
		}
		return out;
	};

	const keyOf = (i: CheckIssue) => `${i.kind}|${i.mod}|${i.dep}`;
	const conflicts = (l: CheckIssue[]) => l.filter((i) => i.kind === 'conflict').length;
	const repair = (start: PackMod[], only: Set<string> | null): PackMod[] => {
		let list = start;
		const skipped = new Set<string>();
		for (let n = 0; n < 200; n++) {
			const issues = analyse(list);
			const next = issues.find((i) => !skipped.has(keyOf(i)) && (!only || only.has(i.mod)) && i.actions.some((a) => a.auto));
			const action = next?.actions.find((a) => a.auto);
			if (!next || !action) break;
			const after = applyTo(list, action.changes);
			skipped.add(keyOf(next));
			if (conflicts(analyse(after)) > conflicts(issues)) continue;
			only?.add(action.name);
			list = after;
		}
		return list;
	};

	let list = mods.map((m) => ({ ...m }));
	let optional: CheckPlan['optional'] = [];
	if (options.add) {
		const wanted = (options.optional ?? []).flatMap((name) => {
			const v = versionsOf(name, extraFiles).find((x) => x.portalStatus === 'available');
			return v ? [{ name, version: v.version, enabled: true }] : [];
		});
		list = applyTo(list, [{ ...options.add, enabled: true }, ...wanted]);
		const entry = list.find((m) => m.name === options.add?.name);
		optional = (entry ? dependenciesOf(entry, extraFiles) : [])
			.filter((d) => d.kind === 'optional' && !mods.some((m) => m.name === d.name && m.enabled))
			.flatMap((d) => {
				const v = versionsOf(d.name, extraFiles).find((x) => x.portalStatus === 'available');
				return v ? [{ name: d.name, version: v.version, recommended: false }] : [];
			});
		list = repair(list, new Set([options.add.name, ...wanted.map((w) => w.name)]));
	}
	if (options.fix) list = repair(list, null);
	const old = new Set(analyse(options.add ? mods : saved).map(keyOf));
	return {
		issues: analyse(list).map((i) => ({ ...i, is_new: !old.has(keyOf(i)) })),
		changes: list
			.filter((m) => !mods.some((b) => b.name === m.name && b.version === m.version && b.enabled === m.enabled))
			.map((m) => ({ name: m.name, version: m.version, enabled: m.enabled })),
		optional,
		unknown: list.filter((m) => m.enabled && !versionOption(m.name, m.version, m.sha1, extraFiles)).map((m) => m.name),
		offline: false
	};
}
