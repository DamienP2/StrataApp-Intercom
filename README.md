# Strata Intercom

Des panels d'ordres virtuels reliés à une matrice RTS ODIN en ST 2110-30 / AES67, dans le
navigateur (poste et téléphone). Chaque panel a son port 4 fils sur l'ODIN : un flux 2110-30
ODIN → Strata, un flux Strata → ODIN. Les touches (DIR, PROD, CAM…, partylines, IFB, groupes)
sont réglées dans le plugin, pas dans AZedit.

- **Panel** : 3 pages de 32 touches. Chaque touche : alias et nom, voyants parler / écouter /
  appel, type, PARLER (appui court : verrouillé, appui long : momentané), écoute et son niveau.
  Un appel fait clignoter la touche, PARLER devient RÉPONDRE.
- **Colonne** : répondre au dernier appelant, micro (vumètre), volume, casque ou haut-parleur,
  journal des appels, tout écouter off, couper micro.
- **Partylines** : parler et écouter sur chaque ligne.
- **Téléphone** : bandeau d'appel, pages, touches sur 2 colonnes, volume, casque, couper micro.

Touches : `port:N` (un port de l'ODIN), `panel:N` (un autre panel Strata), `pl:<alias>`
(partyline, mix-minus), `ifb:<alias>` (le programme baisse quand on parle), groupe (plusieurs
cibles). Le port du panel est toujours entendu. Un appel : un autre panel qui parle à celui-ci,
ou de la voix (seuil d'appel) sur le port du panel ou sur un port d'une touche non écoutée.

## Audio

Navigateur ↔ plugin : WebSocket, PCM 16 bits mono 48 kHz par trames de 10 ms, tampon de gigue
adaptatif des deux côtés. Annulation d'écho du navigateur en haut-parleur (et lecture baissée
pendant qu'on parle). Le micro demande HTTPS : passer par le Core.

Plugin ↔ ODIN : les flux audio MXL du Core (`2110/<id>`), mixés toutes les 10 ms. Chaque bloc
envoyé est posé à son instant sur l'heure de MXL, à la suite du précédent (`src/pace.rs`,
`write_at`) : un retard du fil est rattrapé d'un coup, un trou (plus de 200 ms) est écrit en
silence. Un flux reçu est lu 20 ms derrière ce qui est écrit ; le recul pris sur un à-coup est
rendu un bloc à la fois, en fondu. Le fil du son passe en `SCHED_FIFO` à `STRATA_RT_PRIORITY`
quand le Core le permet (`src/rt.rs`) et n'interroge jamais le Core. Compteurs dans l'état d'un
panel (`audio` : `late`, `holes`, `underruns`, `realtime`), montrés à côté de la matrice quand
ils ne sont pas nuls. Core 0.5.153 au moins (anneau MXL de 500 ms).

## Réglages

Dans le Core :

- *Matériel* : déclarer les flux 2110-30 de l'ODIN (réception, préfixe 239.69.x.x) et ceux vers
  l'ODIN (émission), SMPTE A 1 ms, PTPv2 domaine 127.
- Plugin *Intercom* : **Matrice** (nom, lien, seuil d'appel ; les ports et leur canal reçu et
  envoyé), **Panels** (port, utilisateur ou groupe), **Lignes** (partylines, IFB et le canal de
  leur programme), **Touches**.
- *Flux › Gestion des flux* (seul endroit du routage) : ce que reçoit chaque port et le
  programme de chaque IFB sont des entrées d'Intercom (onglet Plugins, `/strata/inputs` : le
  premier son de la source) ; chaque port est un canal de sortie qui prend un flux ST 2110 son
  envoyé (`/strata/outputs`). *Réglages › Intercom › Flux* les montre en lecture, un lien vers
  leur ligne. Un flux envoyé ne va qu'à un port.

Dans AZedit, onglet ST-2110-30 : les flux de l'ODIN vers Strata et la réception des flux de
Strata, puis chaque port 4 fils routé vers les panels et partylines réels.

Droits (groupe Intercom) : `intercom.access` (accès), `intercom.talk` (parler),
`intercom.setup` (tous les panels, réglage des touches).

## Développement

```sh
cd web && npm install && npm run build && cd ..
STRATA_INTERCOM_DEV=1 STRATA_APP_DATA=/tmp/intercom cargo run --release
```

Le plugin écoute sur `127.0.0.1:8108` (`STRATA_APP_BIND`). `npm run dev` dans `web/` relaie
`/api` vers `INTERCOM` (par défaut `127.0.0.1:8108`).

Vérifications : `cargo clippy --release --all-targets -- -D warnings`, `cargo test --release`,
`npm run build`.

## Publication

Action *Release* avec la version, ou un tag `v*` : archive
`intercom-<version>-linux-x86_64.tar.gz`, `release.json` et `SHA256SUMS`.
