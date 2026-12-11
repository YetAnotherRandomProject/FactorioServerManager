# Plugins

Les plugins adaptent le manager aux besoins de chacun, comme des mods Minecraft : ce sont des
programmes indépendants, avec **tous les droits** (réseau, fichiers, commandes du jeu), qui parlent au
manager à travers une API qu'il leur fournit. Ils ne sont pas isolés : l'admin n'installe que des
plugins en qui il a confiance.

## Principe

Le manager contient un **hôte de plugins**. L'API est définie une seule fois, en JSON-RPC 2.0, et
chaque type de plugin y accède à sa façon :

| Type | Le plugin fournit | État |
|---|---|---|
| `process` | un exécutable ; le manager le lance et lui parle en JSON-RPC, un message JSON par ligne, sur stdin/stdout | **disponible** |
| `lua` | un `main.lua` (Lua 5.4 complet, module `fsm` pour l'API) | phase 3 |
| `wasm` | un `.wasm` (Component Model, API décrite en WIT) | phase 4 |

Le JSON-RPC du type `process` *est* l'API. Les types `lua` et `wasm` en seront des adaptateurs.

Ce qui ne fait pas partie du cœur devient un plugin livré à part, dans son propre dépôt :

- **Pont WebSocket** ([`fsm-plugin-websocket`](https://github.com/YetAnotherRandomProject/fsm-plugin-websocket)) :
  expose la même API JSON-RPC sur une WebSocket. Un programme qui tourne ailleurs s'y connecte et
  devient un plugin distant.
- **Webhooks HTTP** : envoie les events choisis vers des URL.
- **Discord** (phase 5) : les notifications actuelles, sorties du cœur.

## Dépôts

Chaque plugin vit dans son propre dépôt GitHub. Le dépôt
[`fsm-plugin-base`](https://github.com/YetAnotherRandomProject/fsm-plugin-base) est un *template* :
on crée un plugin en partant de lui (bouton **Use this template**, ou
`gh repo create <owner>/fsm-plugin-<nom> --template YetAnotherRandomProject/fsm-plugin-base`).
Sa CI construit le paquet et l'attache à chaque release (tag `v*`).

Le manager installe un plugin depuis :

- un dépôt GitHub (`owner/repo`) : il prend le premier asset `.zip` de la dernière release ;
- un zip envoyé depuis l'interface.

## Paquet

Un zip avec `plugin.json` à la racine (ou dans un unique dossier racine) :

```json
{
  "id": "hello",
  "name": "Hello",
  "version": "1.0.0",
  "api": 1,
  "type": "process",
  "main": "bin/{arch}/hello",
  "args": [],
  "description": "Souhaite la bienvenue aux joueurs.",
  "authors": ["moi"],
  "repository": "owner/fsm-plugin-hello",
  "depends": [],
  "optional_depends": [],
  "lua_console": false,
  "settings": [
    { "key": "greeting", "type": "string", "label": "Message", "default": "Bienvenue {player} !" },
    { "key": "token", "type": "secret", "label": "Jeton" }
  ]
}
```

- `id` : lettres minuscules, chiffres, `-` et `_`, 64 caractères au plus.
- `api` : version de l'API visée (actuellement **1**).
- `main` : chemin dans le paquet ; `{arch}` est remplacé par `x86_64` ou `aarch64`.
- `depends` : plugins qui doivent être actifs avant celui-ci ; `optional_depends` : démarrés avant s'ils sont là.
- `lua_console` : **à déclarer** si le plugin envoie des commandes Lua (`/c`, `/sc`) : la partie perd
  alors définitivement ses succès Steam. L'interface l'affiche à l'installation ; le manager l'écrit aussi
  dans le journal de la partie à chaque commande Lua d'un plugin.
- `settings` : réglages éditables dans l'interface. Types : `string`, `text`, `number`, `integer`,
  `boolean`, `secret` (jamais renvoyé à l'interface), `select` (avec `options`).

Sur le serveur : `/data/plugins/<id>/package` (le paquet décompressé) et `/data/plugins/<id>/data`
(dossier de travail du plugin, gardé entre les mises à jour).

## Cycle de vie (type `process`)

1. Le manager lance `main` avec `args`, dossier courant `data/`, et l'environnement :
   `FSM_PLUGIN_ID`, `FSM_PLUGIN_DIR` (le paquet), `FSM_DATA_DIR`, `FSM_API_VERSION`, `FSM_MANAGER_VERSION`.
2. Il envoie la requête `initialize` ; le plugin répond (éventuellement avec ses abonnements).
3. Events et appels circulent dans les deux sens.
4. À la désactivation : requête `shutdown` (3 s pour répondre), fermeture de stdin, puis arrêt forcé.
5. Si le processus s'arrête tout seul, le manager le relance (1 s, 5 s, 30 s…) ; après 5 arrêts en
   10 minutes, le plugin est mis en erreur et n'est plus relancé.

Tout ce que le plugin écrit sur **stderr** va dans son journal (visible dans l'interface).

## Protocole

JSON-RPC 2.0, un objet JSON par ligne (UTF-8, `\n`), dans les deux sens. Une requête a un `id` et
attend une réponse (`result` ou `error`) ; une notification n'en a pas.

### Du manager vers le plugin

| Méthode | Type | Paramètres | Réponse attendue |
|---|---|---|---|
| `initialize` | requête | `api`, `plugin` (`id`, `version`), `manager` (`version`), `settings`, `data_dir`, `http_base` (`/api/ext/<id>`), `game` (état) | `{ "subscribe": [motifs] }` (facultatif) |
| `event` | notification | `name`, `data`, `at` (ms) | — |
| `hook` | requête | `name`, `data` | `{ "cancel": true, "reason": "…" }` pour annuler, sinon `{}` (2 s max) |
| `command` | notification | `name`, `player`, `args` (texte après la commande) | — |
| `service` | requête | `from`, `name`, `params` | résultat du service |
| `settings_changed` | notification | `settings` | — |
| `http` | requête | voir [Routes HTTP et WebSocket](#routes-http-et-websocket) | `status`, `headers`, `body`/`body_base64`/`json` (30 s max) |
| `ws.open` | requête | `conn`, `path`, `query`, `headers`, `user` | `{ "accept": true }` pour accepter (10 s max) |
| `ws.message` | notification | `conn`, `text` ou `binary` (base64) | — |
| `ws.close` | notification | `conn`, `code`, `reason` (fermée par le client) | — |
| `shutdown` | requête | — | `{}` |

### Du plugin vers le manager

| Méthode | Paramètres | Résultat |
|---|---|---|
| `events.subscribe` / `events.unsubscribe` | `patterns` : liste de motifs | `{}` |
| `events.emit` | `name`, `data` | publie `plugin.<id>.<name>` |
| `log` | `level` (`info`, `warn`, `error`), `message` | `{}` |
| `game.status` | — | état de la partie (`status`, `save_id`, `version`, `players`…) |
| `game.rcon` | `command` | sortie de la commande (toute commande, Lua comprise) |
| `game.chat` | `message` | message dans le chat |
| `game.whisper` | `player`, `message` | |
| `game.kick` / `game.ban` | `player`, `reason` | |
| `game.unban` | `player` | |
| `game.start` | `save_id` (facultatif : la dernière partie) | |
| `game.stop` / `game.restart` | — | |
| `saves.list` | — | saves (`id`, `name`, `game_version`, `active`…) |
| `saves.backup` | `save_id` (facultatif : la partie en cours), `note` | `{ "file": … }` |
| `storage.get` / `storage.set` / `storage.delete` / `storage.keys` | `key`, `value` | clé/valeur JSON propre au plugin |
| `settings.get` | — | réglages du plugin |
| `commands.register` / `commands.unregister` | `name`, `description` | commande de chat `!name` |
| `services.register` | `name` | le plugin répond aux requêtes `service` de ce nom |
| `services.call` | `plugin`, `name`, `params` | résultat renvoyé par l'autre plugin (10 s max) |
| `plugins.list` | — | plugins installés (`id`, `version`, `state`) |
| `http.register` | `path` (préfixe, `/` par défaut), `auth` (`public`, `moderator`, `admin` par défaut, `owner`) | `{ "url": "/api/ext/<id>/…" }` |
| `http.unregister` | `path` | `{}` |
| `ws.send` | `conn`, `text` ou `binary` (base64) | `{}` |
| `ws.close` | `conn`, `code` (1000), `reason` | `{}` |

Les requêtes d'un plugin sont traitées **dans l'ordre d'arrivée**, une à la fois (sauf `services.call`,
traitée à part). Le manager peut envoyer des events pendant qu'un plugin attend une réponse.

Erreurs : codes JSON-RPC standard (`-32601` méthode inconnue, `-32602` paramètres invalides) et
`-32000` pour un échec de l'action (message lisible dans `message`).

### Events

Un motif est un nom exact, ou un préfixe suivi de `*` (`game.*`, `manager.player_*`, `*`).

- `game.<event>` : les events de la sonde native (voir [PROBE-EVENTS.md](PROBE-EVENTS.md)), sans
  le préfixe `on_` : `game.player_joined_game`, `game.research_finished`, `game.rocket_launched`… `data` est
  l'objet envoyé par la sonde, sans `ev`.
- `manager.<event>` :
  - `manager.start` (`save`, `version`), `manager.stop` (`save`), `manager.crash` (`save`, `detail`) ;
  - `manager.player_joined` / `manager.player_left` (`player`), `manager.chat` (`player`, `message`) ;
  - `manager.backup_ok` / `manager.backup_failed` (`save`, `detail`), `manager.migration_done`
    (`save`, `version`), `manager.headless` (`version`) ;
  - `manager.plugin_enabled` / `manager.plugin_disabled` (`id`).
- `plugin.<id>.<name>` : events publiés par les plugins (`events.emit`).

### Hooks (events annulables)

| Hook | Données | Effet d'une annulation |
|---|---|---|
| `manager.before_stop` | `save`, `restart` (bool) | l'arrêt ou le redémarrage demandé depuis l'interface est refusé avec la raison |

Un plugin reçoit un hook s'il est abonné à son nom. Sans réponse en 2 s, le hook est ignoré.

### Commandes de chat

Un plugin enregistre `!nom` avec `commands.register`. Quand un joueur écrit `!nom texte` dans le chat,
le plugin reçoit la notification `command` (`name`, `player`, `args` = `texte`). Fonctionne sans mod :
le manager lit le chat dans la sortie du serveur.

### Routes HTTP et WebSocket

Un plugin monte des routes sous **`/api/ext/<id>/…`** avec `http.register`, par exemple
`{ "path": "/stats", "auth": "moderator" }` pour `/api/ext/<id>/stats` et tout ce qui est en dessous.
Le préfixe le plus long l'emporte ; `/` couvre tout. Les routes sont oubliées à l'arrêt du plugin :
il les déclare à chaque démarrage.

- **Authentification** : le manager vérifie la session (cookie de l'interface) et le rôle avant de
  relayer. `public` laisse passer tout le monde (webhooks entrants, pont WebSocket) : au plugin de
  vérifier un jeton s'il en faut un. Le cookie de session n'est jamais transmis au plugin, et le
  plugin ne peut pas en poser (`set-cookie` ignoré).
- **HTTP** : requête `http` avec `method`, `path` (après `/api/ext/<id>`), `query` (brute), `headers`
  (noms en minuscules), `user` (`username`, `role`, ou `null`) et le corps en `body` (texte UTF-8) ou
  `body_base64` (8 Mo au plus). Réponse : `status` (200), `headers`, et `body` (texte), `body_base64`
  ou `json` (sérialisé, `content-type: application/json`).
- **WebSocket** : à la demande d'ouverture, requête `ws.open` (mêmes champs, plus `conn`, l'identifiant
  de la connexion). Le plugin accepte avec `{ "accept": true }` ou refuse avec
  `{ "accept": false, "status": 401, "reason": "…" }`. Il peut écrire avec `ws.send` dès `ws.open`.
  Les messages du client arrivent en `ws.message`, sa fermeture en `ws.close`. À l'arrêt du plugin,
  ses WebSockets sont fermées (code 1001). Messages de 8 Mo au plus.

## API HTTP du manager

| Route | Rôle | Effet |
|---|---|---|
| `GET /api/plugins` | modérateur | plugins installés, état, réglages (secrets masqués) |
| `POST /api/plugins/install` `{ "repo": "owner/repo" }` | propriétaire | installe la dernière release |
| `POST /api/plugins/upload` (multipart `file`) | propriétaire | installe un zip |
| `POST /api/plugins/{id}/update` | propriétaire | réinstalle la dernière release du dépôt |
| `POST /api/plugins/{id}/enable` / `disable` | propriétaire | |
| `PUT /api/plugins/{id}/settings` | admin | modifie les réglages (secret vide = inchangé) |
| `GET /api/plugins/{id}/logs` | modérateur | journal du plugin |
| `DELETE /api/plugins/{id}` | propriétaire | désinstalle (garde `data/` si `?keep_data=1`) |
| `ANY /api/ext/{id}/…` | selon la route | routes HTTP et WebSocket du plugin |

## Phases

1. **Hôte, API JSON-RPC et plugins `process`**, installation depuis GitHub ou un zip, API HTTP. *Fait.*
2. **Routes HTTP/WebSocket** montées par les plugins (`/api/ext/<id>/…`) et plugin **Pont WebSocket**. *Fait.*
3. Plugins **Lua**.
4. Plugins **WASM**.
5. **Discord** et **Webhooks HTTP** en plugins ; page Plugins dans l'interface web.
