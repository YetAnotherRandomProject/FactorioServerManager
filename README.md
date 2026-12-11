# Factorio Server Manager

Serveur manager pour Factorio : il fait tourner le serveur headless officiel et l'administre depuis une
interface web. Linux et Docker uniquement (il n'existe pas de headless Windows).

- **Saves** : upload, analyse des mods et versions, activation, renommage, sauvegardes planifiées et restauration.
- **Mods et modpacks** : téléchargement depuis le portail, mises à jour (y compris pendant la partie), réglages des mods, DLC et mods intégrés.
- **Headless** : installation et migration des versions de Factorio, réglages du serveur modifiables à chaud.
- **Console et joueurs** : RCON, journal en direct, listes d'admins, de bannis et blanche, métriques.
- **Sonde native** (`fmm-probe`) : les events du jeu (217 sur 227) sans aucun mod, les succès Steam restent actifs. Voir [docs/PROBE.md](docs/PROBE.md).
- **Notifications Discord**.
- **Mod manager de bureau** : l'application [FactorioModManager](https://github.com/YetAnotherRandomProject/FactorioModManager) récupère les mods de la partie en cours depuis ce serveur.

## Lancer avec Docker

```sh
docker run -d -p 8080:8080 -p 34197:34197/udp -v fmm-data:/data ocelus/fmm-server
```

Ou `docker compose -f deploy/compose.yaml up -d` depuis ce dépôt. L'interface est sur le port 8080 ; un
reverse proxy HTTPS est conseillé si elle est exposée sur Internet. `deploy/compose.dokploy.yaml` sert au
déploiement Dokploy.

## Structure

- `crates/fmm-server` : le serveur (API HTTP, gestion de la partie) ;
- `crates/fmm-probe` : la sonde native chargée dans le headless (`LD_PRELOAD`) ;
- `crates/fmm-core` : sous-module [fmm-core](https://github.com/YetAnotherRandomProject/fmm-core) (versions, saves, portail de mods, dépôt de mods), partagé avec le mod manager ;
- `web` : l'interface d'administration (SvelteKit) ;
- `deploy` : Dockerfile et fichiers compose ;
- `docs` : plan, sonde, events ; `tools` : générateur des données de la sonde et spike.

## Développement

`crates/fmm-core` est le sous-module Git [fmm-core](https://github.com/YetAnotherRandomProject/fmm-core), partagé avec l'autre projet. Cloner avec
`git clone --recurse-submodules`, ou lancer `git submodule update --init` dans un clone existant.
Une modification de fmm-core se commite et se pousse dans le sous-module, puis on commite le
nouveau pointeur ici.

Le serveur ne compile réellement que sous Linux ; sous Windows, utiliser Docker :

```sh
cargo test --workspace                          # Linux
cd web && npm ci && npm run dev                 # interface web
docker build -f deploy/Dockerfile -t fmm-server .
```

## Publier une version

1. Mettre à jour `version` dans `[workspace.package]` du `Cargo.toml` racine (et `Cargo.lock`), commiter.
2. `git tag vX.Y.Z && git push origin vX.Y.Z` : le workflow **Docker** publie l'image `X.Y.Z` et `X.Y`
   (amd64 et arm64). Chaque push sur `master` publie `latest`.
