# Strata Intercom

Des panels d'ordres virtuels reliés à une matrice RTS ODIN en ST 2110-30, dans le navigateur
(poste et téléphone). Vers la matrice, uniquement du ST 2110-30 : une passerelle 2110 ↔ Dante fait
le lien avec son réseau OMNEO. Chaque panel a son port 4 fils sur l'ODIN : un flux reçu, un flux
envoyé. Les touches (DIR, PROD, CAM…, partylines, IFB, groupes) sont réglées dans le plugin, pas
dans AZedit.

- **Panel** : 3 pages de 32 touches. Toute la touche sert à parler (appui court : verrouillé,
  appui long : momentané), le bas à écouter, avec le niveau. Rouge : je parle, vert : j'écoute,
  ambre : on m'appelle (l'appui répond). Un point ambre signale un appel sur une autre page.
- **Colonne** : répondre au dernier appelant, ce qui est en cours toutes pages confondues (à
  couper d'un clic), journal des appels, micro (vumètre), volume, casque ou haut-parleur, écoutes
  off, couper micro.
- **Partylines** : parler et écouter sur chaque ligne, qui y est ; si une touche du panel la joint,
  selon ce qu'elle permet.
- **Modifier** (droit sur les touches de ce panel) : glisser un panel, un port, une partyline ou un IFB sur une
  case, déplacer une touche (d'une page à l'autre aussi), cliquer pour la régler.
- **Téléphone** : bandeau d'appel, pages, touches sur 2 colonnes, volume, casque, couper micro.

- **À distance** (`src/remote.rs`, `web/src/remote/`) : un réglage du panel. Il a alors sa propre
  adresse (`/l/<16 caractères>`), sans compte Strata, au téléphone ou sur un ordinateur, et se
  conduit comme en régie : touches, appels, répondre, écoutes. Une seule personne à la fois ; on la
  coupe depuis *Panels* ou depuis *Core › Gate*. Dehors, il passe par Strata Gate.

Une touche permet de parler, d'écouter, ou les deux (`canTalk`, `canListen` ; pas dit : les deux).
Un droit retiré coupe tout de suite, et le micro ne se rouvre pas quand il revient.

Une touche déplacée garde sa parole et son écoute ; remplacée ou supprimée, elle est coupée.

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

- *Entrées* et *Sorties* : les flux ST 2110 son échangés avec la passerelle.
- Plugin *Intercom* (administrateurs ; les autres, avec un de ces droits, ont les mêmes pages dans
  Intercom, par la roue du menu), des pages du plugin (`src/setup.rs`, `web/src/Setup.tsx`) qui enregistrent
  aussitôt :
  - **Matrice** : nom, lien, seuil d'appel ; les ports, ce qu'ils reçoivent et envoient avec leur
    niveau, qui s'en sert ;
  - **Panels** : port, utilisateur ou groupe, à distance (son adresse, en changer, couper), qui l'a
    ouvert ; dupliquer (avec ses touches, sans
    port) ;
  - **Lignes** : partylines et IFB ;
  - **Touches** : les touches de chaque panel ; « Copier vers… » un autre panel (sauf la touche qui
    viserait ce panel) ;
  - **Liaisons** (`web/src/Links.tsx`) : qui parle à quoi, qui écoute quoi, en liens (IFB ou
    partylines) ou en matrice. Une liaison est une touche du panel et ses droits : en ajouter une
    pose une touche sur la première place libre, la retirer l'efface. Ce que donne une touche de
    groupe se règle dans Touches.
- *Routage* (seul endroit où relier Intercom au reste) : ce que reçoit chaque port (du son ST 2110 seulement) et
  le programme de chaque IFB sont des entrées d'Intercom (`/strata/inputs`) ; chaque port est un
  canal de sortie qui prend une sortie ST 2110 son (`/strata/outputs`). Une sortie ne va qu'à un
  port.

Renommer une ligne ou renuméroter un port ou un panel : les touches suivent. Renuméroter un port
défait sa sortie dans le Routage. Supprimer un port, un panel ou une ligne efface les touches qui ne
visaient que lui (leur nombre est montré avant).

Dans la passerelle : les flux de l'ODIN (Dante) vers Strata en ST 2110-30, et ceux de Strata vers
l'ODIN. Dans AZedit : chaque port 4 fils routé vers les panels et partylines réels.

## Droits

Chaque route demande `intercom.access` (voir) et le droit de son geste ; un administrateur les a tous.

| Droit | Geste |
|---|---|
| `intercom.talk` | parler |
| `intercom.keys` | changer les touches de ses panels (les siens, ceux de son groupe, ceux de tous) |
| `intercom.keys.all` | changer les touches des autres panels, sans les ouvrir |
| `intercom.open.all` | ouvrir tous les panels |
| `intercom.routing` | la matrice, ses ports, les IFB, leurs liaisons |
| `intercom.panels` | créer, changer, dupliquer, supprimer un panel |
| `intercom.lines` | les partylines et leurs liaisons |

Dans *Liaisons*, un panel vers un autre est une touche : le droit sur les touches de ce panel.
« Copier vers… » demande le droit sur les touches du panel remplacé et de voir l'autre. Relier un
port ou un programme à un son se fait dans le Core (administrateurs).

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
