# Architecture de PalaClips

> Référence technique.

## 1. Vue d'ensemble

```
┌──────────────────────────── processus palaclips.exe ─────────────────────────────┐
│                                                                                  │
│  Zone de notification · raccourcis globaux · instance unique · mises à jour      │
│                       (crates/app, Slint)                                        │
│        │ actions   ▲ événements                         ┌──────────────────────┐ │
│        ▼           │                                    │ Fenêtre              │ │
│  ┌───────────── palaclips-engine ──────────────┐        │ créée à la demande,  │ │
│  │ EngineHandle (canal de commandes)           │◄──────►│ détruite à la        │ │
│  │                                             │        │ fermeture            │ │
│  │  capture ─► pacer CFR ─► encode vidéo ─┐    │        └──────────────────────┘ │
│  │                                        ├─► fan-out ─┬─► replay (PacketRing)  │ │
│  │  audio x N ─► combleur ─► encode son ──┘            └─► record (mux hybride) │ │
│  │                                                                             │ │
│  │  sources (sessions audio, processus, écrans)   library (index des clips)    │ │
│  └─────────────────────────────────────────────┘                                │
└──────────────────────────────────────────────────────────────────────────────────┘
```

Un seul processus. La fenêtre et ses ressources n'existent que quand elle est ouverte
(APP-02, PERF-01).

## 2. Crates et modules

| Chemin | Rôle | Dépend de l'interface ? |
|---|---|---|
| `crates/engine` | Capture, audio, encodage, replay, mux, sources, bibliothèque de clips | **Non, jamais** |
| `crates/cli` | Banc de test du moteur, une sous-commande par phase | Non |
| `crates/app-core` | Logique de l'app : réglages, état, réactions aux événements du moteur, bibliothèque, export, compression, raccourcis, textes, règles d'affichage (`view`) | **Non, jamais** |
| `crates/app` | App native (Slint) : fenêtre, pages État, Galerie, Capture, Audio, Compression et Réglages, lecteur, zone de notification, raccourcis, instance unique, démarrage avec Windows, toasts, assistant de premier lancement, mises à jour, installateur | Oui |

`AppCore` (`crates/app-core/src/app/`) tient les réglages, le moteur et l'`AppStatus`. Il parle au
système par le trait `Shell` (`shell.rs`) : émettre un `AppEvent`, afficher un toast, jouer un son,
rafraîchir la zone de notification, prendre ou rendre un raccourci. `NativeShell`
(`crates/app/src/shell.rs`) l'implémente.

Armer, sauvegarder ou enregistrer passe toujours par `AppCore::run`
(`crates/app-core/src/actions.rs`), que la demande vienne d'un bouton, d'un raccourci ou de la zone de
notification : une action réussie y efface l'alerte laissée par un échec précédent.

Dans `crates/app`, l'interface vit sur le fil principal. `AppCore` appelle `NativeShell` depuis ses
propres fils : les `AppEvent` et la zone de notification sont renvoyés au fil principal
(`app::on_main_thread`), les toasts, les sons et le démarrage avec Windows restent sur le fil appelant.
Windows lie un raccourci au fil qui le prend : demandé depuis un autre fil, il passe par le fil principal
(`shortcuts.rs`). Pour la saisie d'un raccourci, `keyboard.rs` lit les touches avant Slint, qui ne donne pas
leur code. La fenêtre
est créée à l'ouverture et détruite à la fermeture : sans fenêtre, aucun `AppEvent` n'est transmis. `page.rs` tient
la navigation, la garde de sortie et la distribution des événements. `status.rs` est la page État : elle
garde son état, ses listes et ses minuteurs, relit `AppCore` à chaque événement et ne se redessine que
si elle est affichée. `status/scene.rs` en tire les valeurs pour les fichiers `ui/*.slint`, et
`worker.rs` fait hors du fil principal les lectures de la bibliothèque, des vignettes et du disque.
`gallery.rs` suit le même modèle pour la Galerie : `view::grid` calcule les cartes visibles, et seules
celles-là existent dans la fenêtre, avec leurs vignettes. `player.rs` tient le lecteur, ouvert depuis
la Galerie ou la page État : la vidéo est dessinée par `engine::player` dans une fenêtre Win32 enfant
(`player/surface.rs`), posée sur la place que la page lui laisse et transparente à la souris.

`capture.rs` et `audio.rs` tiennent les deux pages qui changent les réglages du moteur. Chacune garde un
brouillon (`draft.rs`, règles dans `view::config_draft`) : un changement est enregistré tout de suite,
sauf s'il redémarre un replay armé. Il attend alors "Appliquer", et la garde de sortie
(`page/leaving.rs`) demande quoi en faire avant de quitter la page. Tant qu'il attend, les changements
suivants de la page attendent avec lui, et "Ne pas appliquer" les retire tous.

La page Capture ne reçoit d'images que si elle est affichée et que la fenêtre a le focus : tous les écrans
et six fenêtres au plus. La page Audio relit les applications qui jouent un son tant qu'elle est affichée,
plus rarement quand la fenêtre perd le focus. Elle lit les périphériques et les fenêtres à l'ouverture et
au retour du focus. Son calibrage a son propre fil et continue si l'on change de page ou si la fenêtre se
ferme : `AppCore` sait qu'il tourne et garde son résultat jusqu'à ce qu'il soit appliqué ou ignoré, pour
la fenêtre suivante. Une liste que Windows ne donne pas reste inconnue (`view::last_list`) : la page dit
pourquoi, sans la prendre pour une liste vide. Les appels au système (aperçus, sessions audio, sélecteur
de fichier) sont dans `capture/system.rs`, `audio/system.rs` et `dialogs.rs`, remplacés pendant les tests.

Quand un réglage redémarre le replay, ou quand la capture se coupe et repart, le moteur n'émet pas
`state_changed` avec `idle` : un changement en attente continue d'attendre. Un `audio_levels` vide et un
`replay_stats` à zéro disent que les niveaux et la mémoire du replay sont perdus. `capture_started` annonce la
nouvelle capture, et `idle` ne vient que si elle ne démarre pas. Pendant un enregistrement, un changement qui
redémarre la capture attend la fin du fichier. Les vumètres et le badge "En capture" suivent donc
`AppCore::captured_config`, les réglages avec lesquels le moteur a démarré la dernière capture (`config` de
`capture_started`, absent du JSON), et non ceux qui viennent d'être enregistrés. Le badge disparaît quand le moteur capture l'écran d'une fenêtre à la place de la fenêtre.

`onboarding.rs` tient l'assistant de premier lancement, affiché à la place du rail et des pages tant que
`onboarding_needed` est vrai. Ses règles sont dans `view/onboarding` : ordre des écrans, vérifications,
réponses et leur effet sur les réglages, récapitulatif, étapes du clip de test. Les encodeurs, le dossier des
clips et les micros sont lus hors du fil principal, et une lecture en échec n'est pas annoncée comme une
absence. Chaque réponse est enregistrée tout de suite (`PageDraft::commit`), même si le replay tourne. La
question suivante attend que la réponse d'une carte soit enregistrée. "Continuer" n'attend pas : un écran ou un
micro refusé se dit alors sous la question suivante. Un dossier n'est gardé qu'après un essai d'écriture.
Le clip de test (`onboarding/trial.rs`) arme le replay, puis attend que la bibliothèque connaisse le clip.
Si la fenêtre est fermée avant la fin, les réponses restent et l'assistant recommence à l'ouverture suivante.

Trois modules servent à plusieurs pages : `meters.rs` (vumètres de l'État et de l'Audio),
`app_icons.rs` (icônes des applications) et `pictures.rs` (vignettes de la Galerie et de l'État).

`discord.rs` suit la copie pour Discord demandée depuis une carte de la Galerie ou de l'État, et la montre dans la
même bande au bas de ces deux pages. Ses règles sont dans `view/discord.rs`, et `AppCore` garde son état : une fenêtre
fermée puis rouverte retrouve la copie. Il n'y a qu'une copie à la fois : en demander une autre annule la précédente,
sauf si c'est le même clip. Un échec, une copie que le presse-papiers refuse et une copie finie hors de vue passent
par les messages et les notifications des autres compressions.

Un échec s'affiche là où l'on est : l'assistant, le lecteur, la Galerie, Compression, l'avis de la page État, ou
le pied des pages Capture, Audio et Réglages. Hors de l'assistant, `view::failures` en
décide. Un réglage refusé ou un calibrage raté se dit
dans le pied de la page affichée, même s'il vient d'une autre (`fail_from` dans `page.rs`). Si la fenêtre est
fermée, `window.rs` et `worker.rs` l'envoient en notification ; un export ou une compression en échec en
reçoit aussi une quand la fenêtre n'a pas le focus.

Les textes viennent de `crates/app-core/locales/` (`fr.json`, `en.json`, `es.json`,
`zh-CN.json`). Les tests de
`i18n/catalogue_tests.rs` refusent un texte écrit dans un fichier `.slint`, une clé inconnue ou inutilisée, et
des langues qui n'ont pas les mêmes clés et paramètres. Les journaux, les erreurs techniques et le rapport de
diagnostic sont en anglais : un autre test refuse un texte français dans le code du moteur et de l'app. Barlow n'a
pas de sinogrammes : `fonts.rs` les fait prendre dans Microsoft YaHei UI, car la police que Windows propose sans
connaître la langue du texte n'a pas tous les caractères simplifiés. Sur un Windows japonais, coréen ou en chinois
traditionnel, la police de Windows reste la première et YaHei comble les manques.

L'app reprend l'instance unique, l'entrée de démarrage et le dossier de données des versions 1.x : une
ancienne et une nouvelle ne tournent pas ensemble. `pwsh scripts/app-isolated.ps1` la lance avec des
réglages de test.

`crates/app-core/src/view/` contient les règles d'affichage sans interface : formats, dates, grille de
la galerie et son état, filtres, sélection, corbeille différée, vumètres, mixage du lecteur, découpe,
zoom de la barre, hauteur de la vidéo et des pistes, partage depuis le lecteur, copie pour Discord, glisser, export, file et
brouillons de compression, choix de clips, cartes de capture et leurs aperçus,
pistes audio, calibrage, brouillon des réglages, sections des réglages (`settings/`), premier lancement
(`onboarding/`), applications ouvertes, alertes fermées, place d'un échec, refus à dire plus tard, garde de sortie. Pour les formats
et la galerie, les tests comparent les résultats à `crates/app-core/fixtures/formats.json`, relevé sur les
versions 1.x.

Modules du moteur (`crates/engine/src/`) :

| Module | Contenu | Phase |
|---|---|---|
| `clock` | `Hns` (QPC en 100 ns), conversions vers bases de temps | 0 (fait) |
| `config` | `EngineConfig` sérialisable + validation | 0 (fait) |
| `events` | `EngineEvent` (contrat moteur → UI) | 0 (fait) |
| `error` | `EngineError` (messages en anglais, texte affiché par code) | 0 (fait) |
| `replay` | `PacketRing` purgé par âge, estimation RAM, `plan_clip`, paquets en RAM ou sur disque (`Spool`) | 0 (file) (fait) / 4 (fait) |
| `capture` | WGC, énumération écrans/fenêtres, pacer CFR, repli (miniatures : phase 5) | 1 (fait) |
| `encode` | FFmpeg (rsmpeg) : NVENC/AMF/QSV, encodeurs CPU (`h264_mf`, SVT-AV1), conversion GPU, détection par test réel ; AAC et Opus | 1 (fait) / 2 / v1.1 |
| `audio` | Loopback mix, micro, process loopback, combleur de silences, détection muette | 2-3 (fait) |
| `sources` | Sessions audio, processus, périphériques | 3 (fait) |
| `foreground` | Fenêtre au premier plan (`ForegroundWatch`), jeu en cours (`CurrentGame`) | 3 (fait) |
| `mux` | `Mp4Writer` multi-pistes titrées (vidéo, replay) ; MP4 hybride | 1-4 (fait) / 6 |
| `paths` | Dossiers connus (Vidéos, LocalAppData), nom des clips, mémoire du processus | 4 (fait) |
| `record` | Enregistrement manuel, découpage, récupération après crash | 6 |
| `library` | Index des clips (SQLite), miniatures, surveillance du dossier, quota | 6 |
| `decode` | Ouverture d'un fichier et décodage FFmpeg communs à `library` et à `player` | v2.0 (fait) |
| `player` | Lecteur de clips natif (`Player`) : image par D3D11VA ou par le processeur, toutes les pistes mélangées, déplacement exact ; utilisé par la CLI et par l'app native | v2.0 (fait) |
| `engine` | `Engine` / `EngineHandle` : orchestration, threads, cycle de vie. `control` (commandes, armement), `recovery` (relance après une coupure), `recording`, `saving`, `calibrating`, `tracks`, `changes`, `estimate`, `tries`, et `pipeline/` (capture, tampons, fichiers) | 4 (fait) / 5 |

Les modules non marqués "fait" n'existent pas encore : ils sont créés dans leur phase. Leur cahier des
charges :

**`capture`**
- Énumérer écrans et fenêtres capturables (`Window::enumerate` + `is_valid()`), avec miniatures.
- Écran choisi (CAP-03) : `CaptureTarget::Monitor { device_name, monitor_path }`. Les noms GDI
  `\\.\DISPLAYn` se renumérotent pendant une session ; `monitor_path` (`monitorDevicePath` de
  `DISPLAYCONFIG_TARGET_DEVICE_NAME`, modèle de l'écran + port) ne change pas. Au démarrage, le
  chemin redonne le nom GDI du moment (`display::device_name_of`) ; un écran débranché donne
  `monitor_missing` au lieu d'un autre écran. Réglage ancien sans chemin : nom GDI, comme avant.
- Session WGC sur la `CaptureTarget` choisie : bordure (`DrawBorderSettings`) et curseur selon
  les réglages.
- Le rappel WGC ne fait qu'un `CopyResource` GPU de `Frame::as_raw_texture` vers la "dernière
  image" (texture BGRA recréée si la taille change). Aucune copie CPU.
- Pacer CFR (`CfrClock`) : tick `n` à `t0 + n / fps` sur l'horloge QPC ; à chaque tick, la
  dernière image reçue est convertie et encodée (doublon si Windows n'a rien envoyé, surplus
  ignorés). Tick en retard → tous les ticks manqués sont émis. `MinUpdateInterval` = moitié de
  la période. Encodeur CPU : au plus une demi-seconde de ticks en retard est émise, les plus
  anciens sont sautés (trou dans les PTS, la synchro A/V tient) ; comptés en retard, ils lèvent
  `cpu_encoder_overloaded`.
- Repli sur l'écran de la fenêtre si la capture de fenêtre échoue → alerte
  `capture_fallback_monitor`.
- Suivre changement de résolution, fermeture de la fenêtre, perte du périphérique D3D.

**`audio`**
- Pistes dans l'ordre : mix complet (somme des pistes, "tout sauf PalaClips" en process loopback
  exclusif, ou loopback d'une sortie suivie à chaud), micro
  (gain appliqué), une par appli (`new_application_loopback_client(pid_parent, true)`).
- Horodatage uniquement par `pu64QPCPosition`.
- Combler les trous par du silence d'après les écarts QPC ; `AUDCLNT_BUFFERFLAGS_SILENT` =
  silence ; jamais d'arrêt sur timeout.
- Mode exclusif d'un jeu (`AUDCLNT_E_DEVICE_IN_USE`) : réessayer chaque seconde et le signaler.
- Rattachement automatique d'une piste à son appli (suivi par nom d'exe) : `AudioSource::
  Application { exe_name }` cherche les PID racines (chaque seconde tant que l'appli n'est pas
  lancée, en comblant du silence) et ouvre un process loopback par racine : une appli lancée en
  plusieurs instances indépendantes (deux `Vesktop.exe` sans parent commun vivant) a un arbre
  par instance. `StreamSum` donne à chaque flux son `GapFiller` (horloge QPC, silences) démarré
  à la position de la piste et additionne les blocs communs, déjà alignés ; le remplisseur de la
  piste les reçoit tels quels (un seul flux = résultat identique à avant). La piste attend aussi
  le handle de chaque processus racine (`SYNCHRONIZE`) et revérifie les racines chaque seconde :
  une instance qui apparaît ou disparaît rouvre les flux. Sans racine, la piste attend le retour
  de l'appli.
- Piste "Jeu" (`AudioSource::Game(CurrentGame)`) : même mécanique, l'exe est le
  "jeu en cours" de `foreground::CurrentGame` : processus fixé par l'utilisateur
  (`AudioSettings::game_exe`), sinon l'appli de la fenêtre capturée, sinon la dernière appli
  passée au premier plan en plein écran ou sans bordure (fenêtre qui couvre son écran, sans
  barre de titre, pas une surcouche), ou dans n'importe quelle fenêtre si son programme est dans le
  dossier d'un jeu Steam (`steam::is_game`). Le classement de l'utilisateur (`EngineConfig::games`)
  passe devant ces critères : une appli de `always` est le jeu dans n'importe quelle fenêtre et
  n'est remplacée que par une autre appli de `always`, ou par un jeu reconnu une fois son
  processus fermé ; une appli de `ignored` ne l'est jamais. Une appli refusée parce que
  le jeu classé tournait encore est réexaminée chaque seconde et au nommage d'un clip pour le
  nom, au rattachement de la piste pour le son, et des deux côtés quand une autre fenêtre passe
  devant ; dans ce dernier cas, elle est oubliée si le jeu classé tourne toujours.
  Limite : un jeu classé fermé puis relancé en moins d'une seconde derrière cette appli peut
  séparer le nom du clip et la piste, jusqu'à ce que sa fenêtre repasse devant.
  Une appli UWP (Microsoft Store) n'est pas reconnue par ce classement quand sa fenêtre
  appartient à `ApplicationFrameHost.exe`.
  `ForegroundWatch` (thread dédié, `SetWinEventHook` `EVENT_SYSTEM_FOREGROUND` +
  `EVENT_OBJECT_LOCATIONCHANGE` de la fenêtre au premier plan) réveille la piste ; elle ne se
  rouvre que si le jeu change.
- Piste à zéro numérique alors que la session de l'appli a du signal → `app_track_silent` :
  piste sans échantillon non nul depuis 3 s, puis crête de session des arbres > 0,001 à deux
  vérifications (une par seconde) → une alerte, réarmée dès que la piste reçoit du signal.
  Les sessions de PalaClips sont ignorées : une capture loopback crée une session de rendu
  "active" dont le vumètre reproduit la sortie. Limite connue : une appli suivie qui
  enregistre elle-même la sortie en loopback (OBS, fond d'écran réactif au son) peut déclencher
  l'alerte alors qu'elle ne joue rien.
- Capture en 48 kHz, stéréo, f32, `autoconvert = true` (le rééchantillonnage et le mixage
  des canaux sont faits par Windows).
- `GapFiller` : position cible = `(qpc + décalage − t0)` en échantillons ; écart > 5 ms →
  silence inséré ou chevauchement coupé ; en dessous, la dérive lissée est corrigée d'une
  image à la fois (au-delà de 1 ms). Fin exacte : `finish_at(fin)`, la piste lit jusqu'à la
  fin (250 ms de grâce + décalage négatif) puis comble.
- Périphérique muet (Windows n'envoie aucun paquet quand rien ne joue) : après 50 ms sans
  paquet, la piste se réveille et comble jusqu'à `maintenant + décalage − 100 ms`, puis
  encode. Elle produit donc des paquets en continu ; aucun réveil quand les données arrivent.
  Même chose pendant l'attente d'un périphérique indisponible.
- Veille du PC : l'horloge QPC continue de tourner pendant que les fils sont arrêtés. `AwakeWatch`
  (`awake.rs`) mesure le temps écoulé entre deux tours de chaque piste, de l'encodage vidéo et de la boucle
  du moteur ; au-delà de 30 s, ils s'arrêtent sur `pc_was_asleep` au lieu de rattraper (384 ko de silence par
  seconde et par piste, plus une image répétée par période). Le moteur relance alors la capture comme après
  une panne (`encoder_reset`). Un fil bloqué aussi longtemps par autre chose est traité de la même façon.
- Décalage de synchro par piste (AUD-11), positif = son retardé.

**`encode`**
- Encodeurs `h264/hevc/av1` × `nvenc/amf/qsv`, et sur le processeur `h264_mf` (MFT logiciel de
  Windows, `hw_encoding=0`, CBR) et `libsvtav1` (`rtc=1:rc=2:lp=2`, M10 jusqu'à 720p30, M12
  au-delà), tous détectés par un encodage de test réel (`video_encoders`, `EncoderInfo.hardware`).
  Réglages → Matériel regroupe le choix de l'encodeur et des codecs de replay et d'enregistrement.
  `video.encoder` conserve les valeurs `auto` (priorité à la carte de l'écran), `hardware` (GPU par
  défaut exigé) et `cpu` du format 3. Le format 4 protège le choix explicite `{ "device": … }`
  des anciennes versions. Revenir à un choix générique rétablit le format 3 sur disque.
- `capture_encoders` teste chaque carte DXGI en 720p60 sur son propre périphérique D3D11.
  La clé associe fournisseur, modèle, sous-système et adresse PCI de rendu, ou LUID si cette
  adresse est inconnue. Plusieurs écrans virtuels peuvent partager la même carte. Le LUID peut
  changer au redémarrage. Une carte choisie absente produit `adapter_unavailable`.
  `working_encoder` et le test du format de sortie respectent ce choix. Le fil `palaclips-wgc`
  crée la session Windows Graphics Capture sur la carte choisie. La première texture est
  vérifiée avant d'ouvrir l'encodeur et partagée avec le second flux. La lecture, l'export
  et la compression conservent leur périphérique par défaut.
- En mode automatique, le moniteur cible ou celui de la fenêtre donne le nom GDI.
  `QueryDisplayConfig` relie ce nom au LUID de sortie, puis DXGI à la carte. En cas
  d'ambiguïté, aucune carte n'est déduite. La validation et le démarrage essaient
  d'abord la carte de l'écran puis le choix habituel de Windows (`try_capture_route`). Si la
  carte de l'écran refuse l'enregistrement et que l'autre fait les deux vidéos, l'autre sert
  dès l'armement ; si elle ne s'ouvre pas, le replay revient sur la carte de l'écran. Sinon le replay reste sur la carte de l'écran et l'enregistrement passe au
  processeur (`record_encoder_cpu`). Changer la qualité d'enregistrement ne redémarre jamais
  le replay : le choix de carte est refait au prochain armement. Matériel ne propose ensemble
  que des codecs qu'une même carte fait. Pour une fenêtre, ce choix et la validation tiennent
  compte de son écran. La page Matériel suit le HWND ouvert par la capture ou l'écran de
  repli et actualise les sorties chaque seconde sans relancer la capture, sauf fenêtre
  réduite ou autre page affichée. Si la carte par défaut encode mais n'a pas le codec du
  replay (`CodecUnavailable`), `stand_in` cherche une autre carte qui l'a, dans l'ordre de
  `capture_encoders`. La validation, l'ouverture et Matériel suivent la même règle : le codec
  choisi sur l'écran d'une carte reste possible quand la fenêtre passe sur l'écran d'une autre.
  L'enregistrement séparé reste avec le replay armé : ses codecs et sa qualité sont ceux de la carte
  du replay. Sans replay, il s'ouvre seul ; si sa carte est alors une autre, elle est essayée aussi.
  La taille et les images par seconde sont validées sur la carte de l'écran du moment : si la
  fenêtre passe ensuite sur l'écran d'une carte qui les refuse, l'armement suivant échoue et dit
  pourquoi. Après une coupure, une carte trouvée en mode automatique qui ne répond pas encore garde
  sa place jusqu'au dernier essai, sans passer au processeur. Si l'écran est illisible et que la
  carte par défaut n'a pas le codec, la carte qui l'a est reprise tout de suite. Un codec ou un
  format refusé passe tout de suite à l'autre carte. Si la carte de l'écran n'est pas celle par
  défaut, qu'elle refuse la vidéo et que le processeur l'encode, l'alerte `replay_encoder_cpu` le
  dit. Une carte de l'écran illisible n'est notée que dans le journal. Le journal nomme la carte
  utilisée et la raison d'un repli. Une carte imposée ne passe pas par ce repli. Le choix effectif
  de la session reste en mémoire sans remplacer `auto` dans les réglages. Matériel compare les
  identifiants des cartes, sans présumer de celle qui calcule les images du jeu.
- Dans Matériel, un processus `--probe-video-formats` par encodeur reçoit le choix de carte
  et de codec sur son entrée standard. La page conserve les résultats par carte et encodeur,
  annule la mesure en quittant la page ou en changeant de carte et permet de la relancer.
  Le processus écrit une ligne JSON par format, d'abord sans limites, puis avec les siennes. Un
  pilote peut le faire planter (Quick Sync en HEVC 10 bits sur un pilote 32.0.101.6790) : les
  lignes déjà reçues restent affichées avec "Test incomplet", et la cause va dans le journal, comme
  celle de chaque format refusé. Il tourne en priorité basse
  et s'arrête avec l'application, même si elle plante (Job Object).
  La mesure peut retarder la capture (jusqu'à 0,4 s relevé avec une carte Intel et une RTX 4060
  mesurées ensemble) : replay armé ou enregistrement en cours, elle ne part que par le bouton. Une
  capture qui commence arrête la mesure en cours.
  Le délai maximal est de 45 secondes par encodeur. Le test détaillé est indépendant du test
  de disponibilité du moteur et ne touche pas au tampon de replay.
  `encode::capabilities` énumère les formats YUV proposés par FFmpeg et lit la chroma et la
  profondeur sur l'image décodée. Les limites de chaque axe sont recherchées sur des images
  dont l'autre côté mesure 256 pixels. La recherche s'arrête à 32768 sans déclarer cette
  borne comme une limite du matériel. L'essai aux deux maxima réunis dépend d'un budget
  mémoire. Sans validation de l'image complète, un astérisque signale les limites séparées.
  Le tableau décrit les combinaisons vérifiées avec le pilote et la version FFmpeg installés.
- Une carte imposée ne donne lieu à aucun repli vers une autre carte ou vers le processeur, sauf
  pour le 2e encodage d'un enregistrement : si la carte le refuse, le processeur le fait et
  l'alerte `record_encoder_cpu` le dit, comme sans carte imposée.
  Sans carte imposée, HEVC reste réservé au matériel. Au démarrage du replay,
  `working_encoder` n'essaie que les encodeurs du codec et du type choisis, et tous seulement si
  aucun de ceux-là ne marche.
- Débit constant : crête égale au débit réglé, tampon d'une seconde (`set_bitrate`). Le pilote AMD ne s'y tient que si
  on le demande (`enforce_hrd=1`). L'app ne le demande pas en H.264 au-dessus de 100 Mb/s, la limite que donne AMD
  pour ce codec. Sans remplissage (`filler_data`), une scène calme prend moins que le débit réglé.
- Encodeur CPU : BGRA → NV12 par le Video Processor dans une texture NV12, une seule relecture
  par texture de staging, puis swscale vers le format de l'encodeur (NV12, ou yuv420p pour
  SVT-AV1). Sans Video Processor (création ou `VideoProcessorBlt` en échec, VM, WARP) :
  relecture BGRA et conversion + mise à l'échelle + bandes noires par swscale (BT.709 limité).
  Les fils créés par l'encodeur (départ dans `mfh264enc.dll` ou `avcodec-*.dll`) passent en
  priorité "en dessous de la normale" à l'ouverture et après la première image
  (`encode::threads`). ENC-04 reste vrai pour le chemin matériel.
- Entrée en frames matérielles `d3d11va` (pool dynamique, `BIND_RENDER_TARGET`) sur le
  périphérique de WGC ; BGRA → NV12 + mise à l'échelle + bandes noires par le D3D11 Video
  Processor (BT.709 limité), écrit directement dans la frame de l'encodeur. QSV : contexte
  dérivé + `av_hwframe_map`.
- Écran HDR : capture FP16 scRGB → `HdrToSdr` (pixel shader : ÷ blanc SDR, sRGB) → BGRA8 →
  même chemin.
- CBR pour le replay, intervalle d'images clés configurable.
- AAC-LC (par défaut) ou Opus (`libopus`) selon `AudioSettings::codec`, 48 kHz stéréo,
  `AudioSettings::bitrate_kbps` (64 à 320 kb/s, 192 par défaut), un encodeur par piste ; PTS = numéro
  d'échantillon, le premier paquet a un PTS négatif (amorçage de 1024 échantillons en AAC, 312 en
  Opus) que la liste d'édition MP4 compense (`start_time = 0`).
- Une seule session matérielle partagée par le replay et l'enregistrement.

**`mux`**
- Replay : MP4 classique écrit dans un thread dédié depuis le `PacketRing`.
- Enregistrement : `movflags +hybrid_fragmented`.
- Titre de chaque piste audio dans les métadonnées.
- Nom : `<Jeu>_<AAAA-MM-JJ_HH-MM-SS>[_replay].mp4` dans `<dossier>/<Jeu>/`.
- Vérification d'espace disque → `disk_almost_full` / `disk_full`. Un export, une compression ou un assemblage qui remplirait le disque est refusé avant d'écrire (v2.2 pour les deux premiers) → `not_enough_space { drive, missing_mb, kept_mb }` : le disque visé n'est pas toujours celui des clips.

**`record`**
- Partage capture et encodeur avec le replay.
- Option "inclure le replay en cours au début".
- Découpage par durée ou taille ; récupération au démarrage d'un fichier interrompu.

**`sources`**
- Sessions audio actives + crête (`get_iaudiosessionmanager` → `get_audiosessionenumerator` →
  `get_process_id`, `get_audiometerinformation`).
- Processus (appli non lancée), résolution exe → PID parent, démarrages/arrêts. `is_running` :
  une liste des processus illisible compte comme une appli ouverte.
- Périphériques audio et changements du périphérique par défaut.
- Persistance par nom d'exe / identifiant de périphérique, jamais par PID.
- Processus par `CreateToolhelp32Snapshot` (PID, PID parent, nom d'exe), sans dépendance.
  PID racines d'une appli (`root_pids`) = processus de cet exe dont le parent n'est pas le même
  exe, triés ; `root_pid` (liste des sessions, jeux) garde le plus petit. L'arbre = la racine et
  tous ses descendants.
- Sessions audio de **toutes** les sorties actives (une appli peut jouer ailleurs que sur la
  sortie par défaut) : PID, exe, état, crête `IAudioMeterInformation`.

**`foreground`**
- Jeu en cours (`CurrentGame`) : piste "Jeu", nom des clips (STO-03), galerie (GAL-01/02).
- Fenêtre au premier plan (`foreground_window`) : `GetForegroundWindow` → PID → nom d'exe,
  rectangle comparé à celui de son écran (thread "per-monitor DPI aware"), style
  `WS_CAPTION` ; surcouche = `WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE` ou `WS_EX_TRANSPARENT`.
  Jeu Steam : chemin du programme (`QueryFullProcessImageNameW`, sans lire la mémoire du jeu) dans
  `steamapps\common\<jeu>`, relu seulement quand la fenêtre change de processus. Un chemin illisible
  ne donne pas de jeu Steam.
  Une fenêtre plein écran qui ne change pas le jeu est notée dans les journaux. Jamais un jeu :
  PalaClips lui-même, ni le shell (`explorer.exe`, menu Démarrer, recherche, écran de
  verrouillage, `ApplicationFrameHost.exe`) sauf s'il est classé en jeu.

**`library`**
- Index SQLite, miniatures, surveillance du dossier, quota, formes d'onde.

### Dépendances prévues (versions stables vérifiées le 2026-10-15)

| Crate | Version | Module | Phase |
|---|---|---|---|
| `windows-capture` | 2.0 | capture | 1 |
| `windows` | 0.62 | capture, audio, sources | 1 |
| `windows-core` | 0.62 | library (Corbeille : code produit par `implement`) | v2.1 |
| `rsmpeg` | 0.18 (FFmpeg 8.x) | encode, mux | 0-1 |
| `wasapi` | 0.26 | audio, sources | 2 |
| `rusqlite` (feature `bundled`) | 0.40 | library | 6 (fait) |
| `notify` | 8.2.2 au moins (avant, l'arrêt d'une surveillance peut bloquer un autre fil) | library (surveillance du dossier, GAL-08) | 6 (fait) |

## 3. Threads et flux de données

La plupart des échanges passent par des canaux **bornés** (`crossbeam-channel`). Le bus de mixage (`MixBus`)
et le lecteur natif partagent plutôt un état entre leurs fils (`Mutex` et `Condvar`). Aucun verrou n'est
tenu pendant un appel système bloquant.

| Thread | Entrée | Sortie | Notes |
|---|---|---|---|
| Capture (callback WGC) | images WGC | "dernière image" (texture GPU) | un `CopyResource`, jamais de travail lourd |
| Vidéo (`palaclips-video`) | dernière image | `AVPacket` vidéo (canal borné) | pacer CFR sur QPC + conversion GPU + encodeur : une seule session matérielle |
| Capture sur une carte choisie (`palaclips-wgc`) | carte graphique, cible | session WGC | ouvre la session sur la carte choisie, puis fait tourner sa file de messages |
| Audio × N (`palaclips-audio-<piste>`, un par source) | WASAPI | `AVPacket` AAC ou Opus (canal borné) | 48 kHz stéréo f32, `WaitForMultipleObjects` (arrêt, données, défaut changé), réveil après 50 ms sans paquet pour combler ; gain, décalage de synchro, `GapFiller`, encodage dans le même fil |
| Moteur (`palaclips-engine`) | commandes (`EngineHandle`) + paquets de tous les flux + alertes des pistes | un `PacketRing` par flux, événements | un seul fil : armer, désarmer, sauvegarder, reconfigurer ; `select` sur les canaux, réveil chaque seconde pour `replay_stats` ; paquets partagés par référence FFmpeg (`av_packet_clone`), sans copie, pour le replay et (phase 6) l'enregistreur |
| Écriture replay (`palaclips-replay-save`) | instantané du `PacketRing` | MP4 | lancée à la sauvegarde, n'arrête pas la capture ; un fil par sauvegarde, attendu à l'arrêt du moteur |
| Enregistreur | paquets | MP4 hybride | écriture continue ; la fin d'un enregistrement ou d'un clip prolongé s'écrit dans son propre fil, attendu à l'arrêt du moteur |
| Sources | sondes Windows | listes + crêtes | actif seulement si l'UI est ouverte ou rattachement en attente |
| Bibliothèque | dossier des clips | index SQLite + miniatures | notifications de fichiers, pas de polling |
| Mesure des formats (`encoder-probe`) | encodeur, carte | lignes du tableau de Matériel | un processus par encodeur, attendu par ce fil |
| Lecteur, fichier (`player-file`) | MP4 | paquets vidéo, échantillons par piste | seul à lire le fichier ; s'arrête à 0,5 s de son et 8 images d'avance, à 10 s de son si seules des images manquent, ou à 96 Mo de paquets |
| Lecteur, image (`player-image`) | paquets vidéo, horloge | fenêtre donnée par l'appelant | décode, convertit et affiche sur le même fil et le même périphérique D3D11 |
| Lecteur, son (`player-sound`) | échantillons par piste | sortie WASAPI partagée, horloge | mélange les pistes et publie la position entendue |

### Horloge (règle 1)

```
vidéo : Frame::timestamp() = SystemRelativeTime (QPC, 100 ns)
audio : GetBuffer → pu64QPCPosition (QPC, 100 ns)
                     │
                     ▼
            t0 = QPC au démarrage de la session
     PTS(vidéo) = n, tick n à t0 + n/fps (QPC)          (t0 = VideoStream::origin)
     PTS(audio) = (qpc − t0).to_samples(48_000)        (après comblement)
```

### Replay

- `PacketRing` par flux, purge par âge, conserve toujours une image clé au début (testé).
  Fenêtre = durée + intervalle d'images clés + 2 s : l'audio arrive ~150 ms après la vidéo
  (comblement, encodage, décalage de synchro) et doit encore couvrir l'image clé de départ.
- Sauvegarde (`plan_clip`, dans le fil moteur, sans verrou) : fin = la plus petite des fins
  disponibles (dernière image + 1 image, dernier paquet audio + sa durée, 1024 échantillons en AAC et 960 en Opus, de chaque
  piste) ; début = image clé ≤ fin − durée ; chaque piste audio part du paquet qui couvre
  cette image clé. Paquets partagés, triés par temps, PTS/DTS décalés du début dans la base
  de chaque flux (premier paquet audio légèrement négatif, compensé par la liste d'édition :
  `start_time = 0`), puis MP4 écrit par `palaclips-replay-save`, qui émet `clip_saved`
  (chemin, durée, latence depuis la commande).
- Stockage disque (`Spool`) : données des paquets dans des segments de 4 s
  (`%LOCALAPPDATA%\com.palawi.palaclips\replay\N\NNNNNNNN.seg`), le ring ne garde que les positions ;
  un segment se supprime dès que plus aucun paquet ne le référence. Chaque armement prend un sous-dossier
  numéroté à lui, gardé par `N.lock` : un clip encore en cours d'écriture, une autre session de Windows ou
  un autre PC gardent leurs segments ; les restes d'une session finie sont effacés à l'armement suivant
  (`replay/place.rs`). Un autre dossier peut être choisi (`replay.disk_dir`) : tout va dans son
  sous-dossier `PalaClips replay`, que la surveillance des clips ignore, et rien n'est effacé ailleurs.
  Dossier absent ou refusé à l'armement : dossier par défaut et alerte `replay_folder_unavailable`
  (`engine/pipeline/buffer.rs`).
- Nom (STO-03) : `<dossier>/<Jeu>/<Jeu>_<AAAA-MM-JJ_HH-MM-SS>_replay.mp4`, `<Jeu>` = exe du
  jeu en cours sans `.exe`, "Bureau" ou "Desktop" (langue de l'app) s'il n'y en a pas ; suffixe
  `_2`, `_3`... si deux sauvegardes tombent dans la même seconde. Dossier par défaut : `Vidéos\PalaClips`
  (`StorageSettings::clips_dir`).
- Redémarrage (RPL-07) : `configure` redémarre la capture et vide le tampon si la zone, la
  vidéo, l'audio, le stockage ou le classement des applis changent ; une
  nouvelle durée ne fait que changer la fenêtre.

## 4. Pistes et métadonnées

| Ordre | Piste | Titre écrit |
|---|---|---|
| 1 | Mix complet : somme des pistes choisies, ou sortie audio entière + micro | `Mix complet` |
| 2 | Micro | `Micro` |
| 3... | Appli (choisie ou "Jeu" automatique) | libellé choisi par l'utilisateur |

Les lecteurs et Discord ne lisent que la piste 1 : c'est pour ça qu'elle contient tout ce qui
est enregistré, micro compris (comme la piste 1 d'OBS envoyée au stream).

- Par défaut (`desktop_in_full_mix: false`), la piste 1 ne capture rien elle-même
  (`AudioSource::TracksMix`) : elle additionne le micro (si `microphone_in_full_mix`), la piste
  Jeu et les pistes d'applis.
- Avec "Audio du bureau" (`desktop_in_full_mix: true`), elle capture tout le son et n'ajoute
  que le micro : ce son contient déjà le jeu et les applis. Source :
  `desktop_excludes_palaclips: true` (défaut) → `AudioSource::DesktopExceptPalaClips`,
  `new_application_loopback_client(notre PID, false)` = mode `EXCLUDE_TARGET_PROCESS_TREE` :
  toutes les sorties sauf PalaClips et ses enfants (sons) ; `false` → `SystemMix`,
  loopback de `output_device_id` (ou de la sortie par défaut), sons de PalaClips compris.
- Mixage (`engine::mixdowns`) : chaque piste ajoutée publie ses échantillons déjà recalés
  (même origine QPC, même index d'échantillon) sur son `MixBus` ; la piste 1 les additionne
  avant l'encodage, puis par un limiteur doux (anticipation 3 ms, plafond −1 dBFS, retour
  80 ms ; vumètre sur le résultat). Elle attend la piste la plus lente au plus
  `max(200 ms, plus grand décalage négatif des pistes ajoutées + 150 ms)`, borné à 1 s, puis
  continue sans elle ; à l'arrêt, elle attend leur fin au plus 2 s. Une piste Jeu qui suit le
  même exe qu'une piste d'appli ajoutée envoie du silence au mixage (pas de doublon). Le
  calibrage force "Audio du bureau" et coupe le micro de la piste 1 pour mesurer chaque
  source seule.

## 5. Lecture des clips (`engine::player`)

`palaclips-cli play <fichier>` lance le lecteur dans une fenêtre et mesure
l'ouverture, les déplacements et la mémoire.

- Trois fils partagent un état (`Mutex` et `Condvar`) : un déplacement
  doit vider d'un coup les paquets, le son et l'horloge. Il augmente `generation`, et chaque fil jette
  ce qui date de la précédente.
- Horloge : l'échantillon entendu (`IAudioClock`), prolongé par QPC entre deux relevés et borné à ce
  qui a été écrit. Sans sortie audio, une sortie muette cadencée par QPC la remplace.
- Synchro : `scripts/player-sync.ps1` la mesure avec des flashs et des bips. Le loopback peut dater le
  son plus tard que l'horloge de la sortie (42 à 43 ms sur un Realtek, `palaclips-cli probe-loopback`) ; le
  script donne donc l'écart selon les deux.
- Déplacement exact : lecture depuis l'image clé précédente, images décodées sans être montrées jusqu'à
  la position demandée. Le son ne part qu'une fois l'image affichée (`Event::Shown`).
- Écran plus lent que le clip : une image n'est affichée que si la suivante n'est pas encore due, sinon elle
  est sautée (`Stats::skipped`). Si le décodage ne suit pas, une image est affichée au moins toutes les
  100 ms environ, et l'image prend du retard sur le son. Au-delà d'une seconde de retard, le lecteur saute à la
  dernière image clé déjà due. En pause, il va droit à l'image de la position.
- Un gain par piste, avec une rampe courte. Coupure et solo sont des règles d'affichage (`view::mix`
  d'`app-core`) ; le moteur ne reçoit que les gains.
- Une piste en retard, plus courte ou absente ne bloque pas la lecture : elle est jouée en silence, après 2 s
  de retard sur les autres, ou dès que les 96 Mo de paquets vidéo en attente sont pleins. Elle se fait
  entendre de nouveau quand son contenu rattrape la lecture. Après une seconde de son arrivant trop tard,
  `Event::TrackTooLate` le dit une fois.
- Du son illisible au milieu d'une piste est remplacé par du silence. `Event::SoundUnreadable` le dit une
  fois par passage abîmé, avec la piste, et `Stats::unreadable_sounds` compte les paquets perdus.
- `Event::Opened` donne une case par piste : une piste sans décodeur y vaut `false`.
- Disque lent : la lecture attend, l'horloge avec elle, et `Stats::file_waits` compte ces attentes.
- Aucun fichier temporaire : les pistes sont décodées en mémoire au fil de la lecture.
- Une seule image attend sur la carte graphique à la fois (`Backlog`). Sans cette limite, le pilote
  Intel gardait plus de 100 Mo de travail en attente pendant les déplacements.
- Fichier abîmé : un paquet audio illisible devient du silence, une image illisible est passée. Un
  déplacement dans une partie abîmée montre la dernière image lisible depuis l'image clé, sinon la première
  qui suit, sinon garde l'image affichée (`Event::Unreadable` au lieu de `Event::Shown`). La lecture s'arrête après
  4 s d'images illisibles de suite, ou si la première position demandée n'a aucune image lisible.
  Une image datée plus de 5 s après son paquet compte comme illisible. `Stats::unreadable` les compte,
  `Stats::unreadable_sounds` compte les paquets audio.
  Seules les erreurs rendues par le décodeur sont vues : en AV1, un paquet vide de sens est sauté sans
  être compté, et une image au contenu abîmé que la carte
  graphique décode quand même est affichée telle quelle.
- Un fichier coupé s'arrête à la fin de son contenu, pas à la durée annoncée, s'il manque plus d'une seconde
  (`Event::Ended { incomplete: true }`). Un son daté plus de 13 s après la position attendue, ou plus de 60 s avant, est ignoré : en lecture continue, le
  lecteur ne prend pas autant d'avance. Une piste qui reprend longtemps après la dernière image peut donc
  rester muette. Si des dates fausses
  remplissent quand même les 96 Mo sans rien laisser à jouer, la lecture s'arrête sur `Event::Failed`.
- Une piste audio sans décodeur reste muette à sa place : les gains gardent leur ordre.
- Si la carte graphique rend une erreur avant la première image, le processeur reprend les paquets déjà
  envoyés depuis l'image clé, puis décode le reste du clip.
- Sortie audio perdue ou bloquée plus d'une seconde : le lecteur en rouvre une. S'il n'en trouve pas,
  ou si la nouvelle est perdue moins de 5 s après son ouverture, il continue sans son et émet
  `Event::Audible(false)`. Pendant la lecture, il réessaie toutes les 3 s, ou toutes les 60 s après deux
  blocages de suite (chaque essai fige alors l'image une seconde), et tout de suite si la sortie par
  défaut change. `Event::Audible(true)` n'arrive qu'une fois le son vraiment sorti.
  Changer de sortie perd le son écrit et pas encore entendu : le tampon (40 ms demandés) et la latence
  de la sortie.
- Lecteur, export et compression partent d'une position par le même code (`packets.rs`) : l'image clé trouvée
  n'est jamais après la position demandée, même quand les images sont réordonnées. Le mélange de l'export et
  de la compression (`library/mixer.rs`) attend une piste en retard 10 s au plus.
- Un volume absent coupe la piste dans le lecteur, et la laisse à plein volume à l'export et à la compression.
- `Event::Failed` (`Read`, `ClipDamaged`, `PlaybackScreenLost`, `PlaybackStopped`) est définitif et n'arrive
  qu'une fois : le son et l'horloge s'arrêtent, l'appelant ouvre un nouveau lecteur.

## 6. Logique de l'app et événements

Sources : `crates/app-core/src/` (`AppCore`), `crates/app-core/src/shell.rs` (`AppEvent`) et
`crates/engine/src/events.rs` (`EngineEvent`).

Textes : `AppCore` et le moteur ne rendent aucune phrase affichée. Une erreur est un
`Localized { code, params }`, que l'interface affiche par `messages.<code>` de
`crates/app-core/locales/*.json`. Un paramètre
peut être un autre `Localized` (`reason`), traduit à son tour ; `detail` est le texte brut
d'une erreur système.

### Actions de `AppCore`

| Méthode | Rôle |
|---|---|
| `status` | état du moteur (`AppStatus` : état, secondes et octets du tampon, source capturée, pistes dans l'ordre avec leur état, alertes actives une par code) |
| `set_config` | `patch` = seulement les champs changés, fusionné dans la config en cours (objet sans `kind` : champ par champ ; objet à `kind` et liste : remplacés entiers) ; si la vidéo ou la capture change : limite du codec puis essai réel d'ouverture de l'encodeur à la taille de sortie (refus = `output_too_large` / `output_unsupported` avec codec et taille, rien n'est appliqué) ; valider, enregistrer `settings.json` (écriture atomique), appliquer au moteur (redémarre le replay si la capture, les sources ou le classement des applis changent) ; refusé si le fichier vient d'une version plus récente |
| `autostart` / `set_autostart` | démarrage avec Windows (APP-04, clé `Run` de l'utilisateur, `crates/app/src/autostart.rs`) ; lancé avec `--autostart` : zone de notification seulement, aucune fenêtre, puis "armer au démarrage" comme d'habitude |
| `feedback` | confirmation de sauvegarde : `{ sound, toast }` (RPL-06), enregistrée dans `settings.json` |
| `reset` | tous les réglages par défaut (APP-07) : moteur, confirmation, raccourcis, thème, démarrage avec Windows désactivé. Le dossier des clips reste si celui par défaut refuse l'écriture, et la vidéo est abaissée quand seul le processeur encode |
| `language` / `set_language` | APP-08 : `system` / `fr` / `en` / `es` / `zh-CN` ; `system` = français, espagnol ou chinois simplifié si Windows s'affiche dans cette langue, anglais sinon ; `set_language` retraduit le menu et l'infobulle de la zone de notification |
| `suspend_hotkeys` / `resume_hotkeys` | pendant la saisie d'un raccourci : sinon `RegisterHotKey` intercepte la combinaison avant la fenêtre |
| `calibrate` | assistant de calibrage (AUD-11) : capture temporaire de l'écran principal, flash + bip 10 s, mesure par piste ; l'état passe par `idle` à la fin, puis le replay qui était armé est réarmé (après une capture coupée, la réponse part d'abord, puis trois essais après 1, 2 et 5 s, et `replay_arm_failed` s'ils échouent) ; renvoie mesures et décalages proposés (rien n'est appliqué) |
| `compress_plan` | plan de compression d'un clip, modifiable ; avec les pistes gardées et les volumes du lecteur (mixées en une piste sans `all_tracks`), plus de copie sans réencodage |
| `compress_add` / `compress_ask` / `compress_jobs` / `compress_cancel` / `compress_clear` | file de compression sur un fil en priorité basse, continue fenêtre fermée ; le nom du fichier est choisi quand sa compression démarre ; événement `CompressChanged` (tâche : `queued`, `running { attempt, fraction }`, `done { path, bytes, attempts, warnings }`, `failed { error }`, `cancelled`). `asked` (`{ ticket, copies }`, ou `null`) : compression demandée par le lecteur ou par "Copier pour Discord" (`compress_ask`), qui la reconnaît à son `ticket` et la suit ; avec `copies`, le fichier est écrit dans `cache\copies\`, puis mis dans le presse-papiers, et n'entre pas dans la bibliothèque (presse-papiers refusé : fichier gardé, `done` avec l'avertissement `clipboard_failed`, et `compress_copy` réessaie) |
| `run` : armer, désarmer, sauvegarder | avec `replay.after_secs` > 0 (RPL-10, v1.2), la sauvegarde écrit le tampon dans un MP4 hybride et y ajoute le direct jusqu'à la fin de la durée après l'appui ; pendant ce temps, un nouvel appui prolonge le même clip |
| `run` : terminer le clip en cours | termine tout de suite le clip en cours (aussi dans le menu de la zone de notification, entrée visible seulement pendant le "après") |
| `run` : enregistrer, arrêter | enregistrement manuel (REC-01/02) : même capture et mêmes encodeurs que le replay (arme le pipeline si besoin, désarmé à la fin s'il ne l'était pas) ; état `recording` ; MP4 hybride (`hybrid_fragmented`, fragment d'1 s, `flush_packets`) ; option `record.include_replay` (REC-04) et découpage `record.split` par durée ou taille sur image clé (REC-05) ; un changement de sources pendant l'enregistrement redémarre le replay à la fin ; calibrage refusé (`recording_running`) |
| `recent_clips` / `storage_status` | derniers clips du dossier ; dossier des clips, espace libre et total du disque |
| `add_preview` / `stop_preview` / `stop_previews` | aperçu en direct d'une cible : session WGC à part, sans curseur ni bordure, ~1 image/s, réduite sur le GPU (≤ 384×216) puis JPEG ; 12 au plus ; toutes arrêtées à la destruction de la fenêtre. Jamais utilisé pour la capture réelle |
| `set_performance_panel` | panneau de performances (APP-12) ouvert ou fermé : le moteur n'envoie `performance_stats` que si le panneau est ouvert **et** la fenêtre visible (coupé à la réduction et à la destruction de la fenêtre) |
| `onboarding_needed` / `first_launch_checks` / `finish_onboarding` | premier lancement guidé (APP-06) : `onboarding_needed` vaut vrai seulement si `settings.json` n'existait pas (`onboarded` absent d'un fichier existant = déjà fait) ; `first_launch_checks` renvoie `{ windows_build, windows_supported (≥ 20348), clips_dir_problem }` (le dossier des clips est créé et testé par un fichier vide aussitôt supprimé) ; `finish_onboarding` écrit `onboarded: true` ("Passer" et "Terminer"), puis arme le replay si `replay.arm_on_startup` ; avant, le moteur démarre sans l'armer ; une réinitialisation des réglages garde `onboarded` |
| `export_diagnostic` / `open_diagnostic` | `diagnostic::entries` + `write_archive` vers le zip choisi : `system.txt` (version, Windows, processeur, mémoire, cartes graphiques et pilotes, HAGS, écrans et HDR, encodeurs, périphériques audio), `settings.json` et `logs/*.log` ; chemin du profil remplacé par `%USERPROFILE%` et nom du PC par `[pc]` partout ; nom d'utilisateur et mots du nom complet du compte (`NetUserGetInfo` niveau 10) remplacés par `[user]` dans les noms de périphériques, les réglages et les journaux (pas dans le reste de `system.txt`, où "RTX 4070 SUPER" se ferait masquer) ; titre de fenêtre capturée masqué ; `system.txt` donne aussi le fuseau horaire (les journaux sont en UTC) et, sous "Fichiers omis", chaque fichier illisible avec sa cause ; erreur `diagnostic_failed { detail }`. Même contenu par `palaclips-cli diagnostic --out` ; `open_diagnostic` ouvre dans l'Explorateur le dernier zip exporté pendant la session |
| `open_clips_dir` | crée le dossier des clips au besoin et l'ouvre dans l'Explorateur ; s'il a disparu alors que la bibliothèque contient des clips, ne crée rien et répond `clips_folder_unreachable` |
| `encoders` | encodeurs matériels et CPU (`{ name, description, codec, hardware, adapter?, failure }`) détectés par encodage de test (ENC-01), mis en cache pour la session. Réglages → Matériel grise les codecs indisponibles sur la carte choisie. |
| `list_clips` / `clip_games` | clips de la bibliothèque (index SQLite) : filtres `game`, `kind` (`replay` / `recording`, d'après le nom), `favorites`, `since_ms`, `search` (nom ou jeu), tri `newest` / `oldest` / `largest` / `longest` / `name`, `limit` ; seuls les clips du dossier courant (racine + un niveau). Chaque clip : `path`, `name`, `game`, `kind`, `modified_ms`, `size_bytes`, `duration_secs`, `fps` (cadence vidéo moyenne, pas d'image du lecteur), `tracks` (titres), `thumbnail`, `favorite` |
| `clip_beside` | clip précédent ou suivant dans la liste de `list_clips` (Page préc. et Page suiv. dans le lecteur) ; un clip que les filtres cachent a ses voisins dans toute la bibliothèque ; rien avant le premier ni après le dernier |
| `get_clip` | un clip de la bibliothèque ; fichier disparu → `file_missing` et retrait de la bibliothèque (`LibraryChanged { removed }`) si le dossier des clips est accessible, chemin inconnu → `clip_unknown`. Sert à ouvrir le lecteur depuis "Derniers clips" |
| `clip_mix` / `set_clip_mix` | GAL-04 : état du lecteur par clip, `{ tracks: [{ volume, mute, solo }], full_mix_chosen }` (colonne `mix` de la bibliothèque, suit le renommage ; volume borné à 0-1) ; `null` = jamais réglé. `full_mix_chosen` = la piste 1 a été coupée ou réactivée à la main, ou le solo donné par le réglage a été relâché ; sinon les réglages `mute_full_mix` et `solo_full_mix` s'appliquent par-dessus : piste 1 coupée, sauf si elle est en solo, ou seule, sauf si une autre piste a été réglée |
| `set_clip_favorite` / `rename_clip` / `trash_clip` / `reveal_clip` | GAL-05 : favori ; renommer le fichier (mêmes règles de nom que les dossiers de jeux, miniature renommée, favori gardé) ; Corbeille (`IFileOperation` + `FOFX_RECYCLEONDELETE`), refusée avec `no_recycle_bin` là où Windows supprimerait pour de bon : le clip revient dans la galerie, qui demande avant `delete_clips_for_good` ; Explorateur sur le fichier. Un chemin absent de la bibliothèque est refusé (`clip_unknown`) |
| `quota_preview` | STO-04 : taille totale et clips qui seraient supprimés (plus anciens, jamais un favori ni un enregistrement en cours) ; relit d'abord tout le dossier : inaccessible → `clips_folder_unreachable`, sous-dossier ou vidéo impossible à lire → `clips_unreadable { path }`, vidéo encore en cours d'écriture ou verrouillée → `clip_busy { name }` (v2.2 : aussi pour un clip renommé alors qu'il est ouvert ailleurs). Exceptions : le dossier par défaut pas encore créé, les sous-dossiers cachés et système de Windows et, quand le dossier des clips est un disque entier, ceux que le compte n'a pas le droit de lire (`WindowsApps`) sans clip connu. Un `.mp4` abîmé est ignoré, donc jamais compté ni supprimé. Sans ce refus, des clips jamais montrés seraient supprimés plus tard |
| `clip_peaks` | forme d'onde de chaque piste, lue dans le clip lui-même : 200 pics (0-255) par seconde, chacun à son temps dans le fichier, sans fichier intermédiaire |
| `clip_files` | GAL-05 : chemins vérifiés des clips glissés hors de la fenêtre ; `library::drag_files` les donne à Windows comme l'Explorateur, en copie seulement, et rend la main au dépôt |
| `copy_clip` | GAL-05 : copie le fichier dans le presse-papiers (`CF_HDROP`) pour le coller dans Discord ou l'Explorateur |
| `start_export` / `cancel_export` | GAL-06/07 : `{ path, name, replaces, start_secs, end_secs, precise, tracks, gains, mix, mix_title }` → id. `gains` : un volume (0-1) par piste choisie, appliqué au mixage (le lecteur envoie ses volumes ; absent = 1). Rapide : copie depuis l'image clé au début ou juste avant ; précis : décodage puis réencodage matériel, ou sur le processeur sans encodeur matériel du codec (même codec, débit de la source) à partir de l'image exacte. Pistes audio choisies (positions parmi les pistes audio), copiées, ou mixées en une piste AAC titrée `mix_title`. Fichier `<name>.mp4` dans le dossier du clip (suffixe `_2`... si pris par un fichier ou par un export en cours), écrit en `.part.mp4` puis renommé (la bibliothèque ignore les `.part`). Avec `replaces` (faux par défaut, `name` ignoré), l'extrait fini prend ensuite la place du clip : `ExportReplaces(path)` demande au lecteur de fermer le fichier, le clip est renommé `<clip>_original.mp4`, l'extrait reçoit son nom, sa date, son favori et son compte dans le quota (son mixage aussi si les pistes sont les mêmes), puis l'ancien fichier va à la Corbeille. À la moindre erreur, le clip reprend sa place et l'extrait reste à côté : `ExportFinished` donne alors son `path` et l'`error`, `replace_in_use` (clip encore ouvert après 5 s, ou en attente de compression), `replace_extract_in_use` (l'extrait est ouvert ailleurs), `replace_extract_gone` (l'extrait a disparu, `path` est `null`), `replace_no_bin`, `replace_incomplete` (l'export a un avertissement : le remplacement n'est pas tenté), `replace_not_recycled` (la Corbeille a échoué), `replace_failed { detail }`, ou `replace_original_aside { name }` quand le clip ne peut pas reprendre sa place en 2 s (il garde alors son nom provisoire et son favori, et rien n'est écrasé). Jusqu'au prochain démarrage, le quota ne supprime ni l'original ni l'extrait d'un remplacement raté, même renommés dans l'app ; un remplacement annulé ne protège rien. `replace_maybe_lost` : l'extrait a pris la place du clip et l'ancien fichier n'est plus là, mais Windows a signalé une erreur. Après un remplacement, les compressions de ce clip échouées, annulées ou encore en préparation quittent la file. La mise à la Corbeille passe par `IFileOperation` et refuse ce que Windows supprimerait définitivement (lecteur réseau ou sans Corbeille, fichier trop gros). Erreur `export_empty` si la partie demandée ne contient aucune image. Événements `ExportProgress { id, progress }` (pas de 1 %) et `ExportFinished { id, source, path, replaced, error, warnings }` (`replaced` : `path` est le clip remplacé, y compris avec `replace_maybe_lost` ; sinon c'est un extrait) ; `warnings` accompagne un export réussi : `export_starts_late { seconds }` quand la première image lisible arrive plus de 0,5 s après le début de la découpe, `export_shorter { seconds }` quand le clip s'arrête avant la fin de la découpe, `export_sound_late { tracks }` quand le son d'une piste mixée arrive plus de 10 s après les autres et manque |
| `can_join` / `next_join` / `start_join` | GAL-09 : `can_join(paths)` compare les clips au premier et refuse avec `join_codec_differs`, `join_encoder_differs`, `join_size_differs`, `join_fps_differs`, `join_sound_differs` ou `join_tracks_differ`. `next_join` donne le numéro avant le départ, parce qu'un événement peut arriver avant la réponse de `start_join(id, paths)`, qui refait le contrôle puis écrit `<premier clip>_assemblage.mp4` à côté du premier clip, dans l'ordre reçu, par copie des paquets et en `.part.mp4` comme un export. `cancel_export(id)` l'arrête et ne laisse aucun fichier. Deux clips ont la même cadence si celle que le fichier déclare (`r_frame_rate`), ou leur moyenne, est la même une fois arrondie. Jusqu'au prochain démarrage, le quota ne supprime ni les clips réunis ni le fichier neuf. Un clip illisible, absent ou inconnu est nommé : `clip_failed { clip, reason }`. Événements `JoinProgress { id, progress }` (pas de 1 %) et `JoinFinished { id, sources, path, error }` |
| `hotkeys` / `set_hotkeys` | raccourcis globaux (APP-05) : `save_replay`, `toggle_replay`, `toggle_recording` (défaut `Ctrl+Alt+F9`) ; refus des touches sans modificateur (sauf F1 à F11 et F13 à F24), des raccourcis système (Alt+F4, Alt+Tab...), de la touche Windows, de Maj + lettre et des doublons ; conflit = `RegisterHotKey` refusé → retour aux raccourcis précédents. `unavailable_hotkeys` donne les actions dont le raccourci est indisponible, `hotkeys_kept_from_games` celles dont la touche seule n'arrive plus au jeu. Limite : les applis qui lisent le clavier sans `RegisterHotKey` (Discord, overlay NVIDIA) ne sont pas détectées |

Mises à jour (`crates/app/src/updates.rs`) : recherche au démarrage puis toutes les 6 h. Une version nouvelle
lève l'alerte `update_available { version }` (info). Installer télécharge l'installeur, vérifie sa
signature minisign puis le lance (`/P /UPDATE`) : c'est lui qui ferme l'app. S'il ne démarre pas ou
s'arrête, l'app continue et le dit. Refusé tant que quelque chose s'écrit : `update_while_recording`,
`update_while_clip` (clip en cours), `update_while_writing` (export, assemblage ou compression). Autres
erreurs : `update_failed { detail }`, `update_none`.
`detail` est un code traduit (`updates/problem.rs`) : `update_unreachable`, `update_server_error`,
`update_unreadable`, `update_refused`, `update_not_written` (disque plein), `update_blocked` (fichier refusé par
Windows, par exemple à cause d'un antivirus), `update_not_started`, `update_stopped`.

### Événements : `AppEvent` et `EngineEvent`

Un événement perdu parce que la file est pleine est écrit dans le journal, sauf les mesures périodiques,
que la suivante remplace.

Le fil `palaclips-events` transmet chaque `EngineEvent` dans `AppEvent::Engine` et tient l'`AppStatus`.

`state_changed` (`idle` quand le replay s'arrête ou ne peut pas repartir, pas quand il redémarre), `capture_started { source, width, height, fps, source_mode, tracks: [{ title, kind }] }` (à l'armement ; `width`/`height`/`fps` = sortie encodée, `source_mode { width, height, refresh_hz }` = taille réelle de l'écran ou de la fenêtre capturée et fréquence de l'écran, `null` pour une fenêtre ; `source` = `Localized` : `source_primary_screen`, `source_screen { name }`, `source_window { exe }`, `source_window_fallback { exe }` ; `kind` = `mix`, `microphone`, `application` ou `game`, car les pistes sont renommables),
`source_changed { source_mode }` (la source change de taille ou l'écran de fréquence pendant la capture, relevé chaque seconde),
`tracks_renamed { tracks: [{ title, kind }] }` (nom de piste ou langue changés pendant le
replay : titres mis à jour sans redémarrage, appliqués au prochain clip), `game_named { exe_name, name }` (nom de jeu choisi et figé ; l'app l'ajoute à
`settings.json`), `track_changed { track, title, state: waiting | capturing | silent | unavailable, source }` (appli ou
périphérique rattaché, `null` pour un mix complet qui ne vient pas d'un périphérique ; émis à chaque changement), `clip_saved { path, duration_secs, save_latency_ms, thumbnail, origin }` (`origin` = `replay`, `post_roll` ou `recording` : le shell joue le carillon pour un replay, le son "clip terminé" à la fin d'un "après", rien pour un enregistrement, qui a déjà son son de fin), `audio_levels { levels }` (crête linéaire 0-1 de chaque piste depuis
le relevé précédent, un nombre par piste dans l'ordre des pistes : l'interface indexe par numéro
de piste, jamais par titre ; 20 Hz fenêtre focalisée, 10 Hz sans focus, coupé
fenêtre réduite ou fermée : `EngineHandle::set_level_rate`, piloté par les événements de la
fenêtre),

`ConfigChanged` (`EngineConfig`) : émis à chaque changement de la
config enregistrée (`set_config`, langue, nom de jeu, réinitialisation).
`HotkeysChanged` (sans contenu) : les raccourcis ont changé. Les pages relisent alors `AppCore`.

`LibraryChanged { removed }` : la bibliothèque a changé (synchro
au démarrage, surveillance du dossier, renommage, Corbeille, quota, changement de dossier) ;
`removed` liste les clips disparus quand on les connaît (Corbeille, quota, fichiers absents d'un
lot de la surveillance). L'État et la galerie relisent leurs clips, les changements étant regroupés en 200 ms ;
le lecteur se ferme si son clip est parti, et les brouillons de compression d'un fichier disparu passent en
erreur. Toute action sur
un clip connu dont le fichier n'existe plus (`known_clip`) répond `file_missing` et retire le clip
de la bibliothèque, ce qui relance l'événement. Si c'est le dossier des clips qui est inaccessible,
la réponse est `clips_folder_unreachable { dir }` et le clip reste dans la bibliothèque ; si Windows
refuse l'accès au fichier, c'est `clip_inaccessible { detail }`, et il reste aussi. Le dossier des
clips est vérifié toutes les 5 s : sa disparition publie `clips_folder_unreachable`, et une
bibliothèque en échec est rechargée tant que le dossier est là. Tant que l'index n'a pas pu s'ouvrir, les actions de la bibliothèque
répondent la cause de l'échec, et `library_loading` seulement pendant le chargement. Le quota ne
compte que les clips dont le fichier est présent. `quota_folder` (réglages) est le dossier pour lequel la
suppression a été acceptée : celui du dernier `quota_preview` du même quota. Dans un autre dossier, le
quota ne supprime rien : il y est accepté s'il n'a rien à supprimer et si aucun `.mp4` n'y est ouvert en
écriture (sinon l'accord attend le prochain changement du dossier), désactivé s'il dépasse. L'accord ne vaut que
pour les clips montrés par l'aperçu : la liste est refaite à l'acceptation, et un clip en plus désactive le quota
sans rien supprimer. `quota_agreed_ms` est
la date de cet accord et la colonne `counted_ms` de l'index celle où un aperçu a compté le clip pour la
première fois. Un clip écrit avant l'accord mais compté après (illisible à ce moment-là, copié depuis,
revenu) n'a été annoncé à personne : tant qu'il y en a un, dépasser le quota le désactive sans rien supprimer.
`quota_agreed_ms` vaut 0 pour un quota réglé avant que cette date existe : `quota_folder` est alors ignoré
au chargement, et le quota est traité comme dans un autre dossier.

`performance_stats { cpu_percent, cpu_max_percent, engine_bytes, buffer_bytes, buffered_secs,
capture: { encoder, width, height, fps, repeated_percent, late_total, late_last_minute,
lag_max_ms } | null }` (chaque seconde, seulement sur demande, `EngineHandle::set_performance`) :
CPU du processus en % de la machine entière (temps CPU ÷ cœurs logiques, comme le Gestionnaire
des tâches), maximum depuis l'armement ; `engine_bytes` = working set privé − tampon × 1,07
(surcharge mesurée, même calcul que PERF-02 dans `engine-memory.ps1`) ; images répétées en % des
10 dernières secondes ; images en retard (encodées plus d'une période après leur instant) depuis
l'armement et sur la dernière minute ; replay désarmé : CPU et RAM seulement, `capture: null`.
`replay_stats`, `recording_stats { elapsed_secs, bytes }` (chaque seconde pendant un
enregistrement ; chaque fichier terminé arrive en `clip_saved`), `post_roll { ends_in_secs }`
(v1.2 : nombre = clip en cours ou prolongé, secondes restantes ; `null` = clip en cours terminé,
le fichier arrive en `clip_saved` ; le shell joue le carillon et le toast "Clip en cours" et
tient `AppStatus.clip_ends_at_ms`, heure de fin en ms Unix), `alert { severity, code, params, message }` (`code` + `params` pour le texte
affiché, `message` en anglais pour les journaux et la CLI), `alert_cleared { code }` (la
condition d'une alerte a disparu : l'app la retire de `AppStatus.alerts`). Alertes de capture
(`events::CAPTURE_ALERTS` : `capture_source_rate_limited`, `capture_gpu_saturated`,
`cpu_encoder_overloaded`, `capture_exclusive_fullscreen`, `replay_restarted`, `replay_folder_unavailable`,
`replay_encoder_cpu`) : retirées à chaque démarrage ou arrêt de capture, et par `alert_cleared` après 5 s
de retour à la normale, sauf les trois dernières.

Une coupure de la capture peut lever plusieurs alertes à la suite (`recording_failed`, `replay_stopped`,
`clip_cut_short`, `encoder_reset`). `react.rs` les regroupe pendant une seconde en une seule notification,
titrée d'après la plus grave. La fermeture de la fenêtre capturée (`captured_window_closed`) n'est pas un échec : sa
notification n'a pas de son (`AppCore::tell_quietly`).

Un échec (`AppCore::tell_failure`) a toujours sa notification et son propre son (`Sound::Failed`) ; les
réglages "Son de confirmation" et "Notification de confirmation" ne coupent que les confirmations. Windows ne joue
qu'un son à la fois : une confirmation ne remplace jamais un son d'échec qui joue encore (`chime.rs`). À la sortie,
`AppCore::shutdown` traite les derniers événements du moteur (2 s au plus) avant de rendre la main.

Une notification est un `Notice` (`notice.rs`) : titre, texte, ce que son clic ouvre (`Opens` : État,
Compression ou un clip dans le lecteur) et, pour un fichier écrit, son bouton "Copier". Le clic et le bouton
reviennent au fil principal (`app::answer`) ; sans eux, la fenêtre ne s'ouvre jamais. La fin d'un export ou
d'une compression est notifiée quand la fenêtre est fermée ou réduite (`AppCore::work_moved`), une seule fois
pour toute la file de compression, sauf une copie, annoncée dès qu'elle est dans le presse-papiers ; leur échec
l'est aussi quand la fenêtre n'a pas le focus. Fenêtre visible, une copie que la page ne montre pas a sa propre
notification (`AppCore::copy_ready`). Une copie pour Discord remplacée par une autre finit sans rien dire.

La zone de notification affiche une `TrayView` (`tray.rs`) calculée d'un bloc : icône (désarmé, estompée ; armé ;
enregistrement, point rouge), infobulle, et entrées avec leur raccourci. "Sauvegarder" est grisé replay
désarmé, "Désarmer" pendant un enregistrement : `Action::refused` donne la raison (`disarm_while_recording`), que
`AppCore::run` rend aussi au raccourci et à la page État. `AppCore::refresh_tray` la recalcule après un changement d'état,
de réglage ou de raccourci et ne l'envoie au shell que si elle a changé.

L'armement automatique (`auto_arm.rs`, réglage `Settings::auto_arm`, désactivé par défaut) n'existe que quand
il est activé : `Shell::watch_windows` signale la fenêtre passée au premier plan, `CurrentGame` dit si c'est le
jeu de la piste "Jeu", et un jeu nouveau arme le replay. Le fil dort tant qu'aucun jeu n'est suivi ; ensuite il
vérifie toutes les 5 s que le jeu tourne encore, et désarme une fois le délai passé, après l'enregistrement ou le
clip en cours (`EngineHandle::end_replay`, que le moteur ignore tant qu'une vidéo s'écrit). Un ordre reste dû
jusqu'à ce que son effet se voie dans l'état : ignoré parce qu'une vidéo commençait, il est redonné après elle. Un jeu relancé
avant la fin du délai n'a jamais été fermé pour lui, et un jeu lancé pendant un enregistrement arme le replay à
la fin de celui-ci. `AppCore::run` note les ordres "Armer" et "Désarmer" : désarmé à la main, le replay attend un jeu
nouveau ; éteint pour une autre raison (panne, redémarrage impossible), il se réarme quand le jeu est relancé, ce que
montre son nouveau numéro de processus. Une application vue une fois en plein écran, comme un navigateur, ne garde plus
le replay armé dès qu'elle repasse en fenêtre à côté d'un vrai jeu ; elle reste connue, et son retour en plein écran
n'est pas un jeu nouveau.

Un armement demandé pour un jeu est annoncé quand le moteur dit l'avoir fait (`AppCore::say_armed`) : notification au nom
du jeu et `Sound::ReplayArmed`. `Passed` garde le jeu entre l'ordre et la réponse ; un ordre donné à la main, un échec
ou un replay déjà armé l'oublie. Le désarmement n'est pas annoncé.

Codes d'alerte stables : `capture_fallback_monitor`, `capture_source_lost`, `capture_source_rate_limited`, `capture_gpu_saturated`, `cpu_encoder_overloaded`, `capture_exclusive_fullscreen`, `app_track_silent`,
`audio_device_changed`, `audio_device_unavailable`, `disk_almost_full`, `disk_full`, `not_enough_space { drive, missing_mb, kept_mb }`, `encoder_reset`, `replay_restarted`, `replay_folder_unavailable { path }`, `no_hardware_encoder`, `no_video_encoder`,
`hotkey_unavailable { keys }` (raccourcis globaux déjà pris, tous dans la même alerte ; cite l'overlay NVIDIA ; une notification sans son les annonce aussi au lancement), `adapter_unavailable` (la carte choisie manque ou aucun de ses encodeurs ne marche : un autre encodeur est à choisir dans Réglages → Matériel), `record_encoder_cpu { reason }` (2e encodage de l'enregistrement refusé par la carte graphique : il passe sur le processeur), `replay_encoder_cpu { reason }` (mode automatique : la carte de l'écran a refusé la vidéo du replay, ou d'un enregistrement lancé seul, et aucune autre ne l'encode : elle passe sur le processeur), `recording_failed { reason }`
(écriture impossible ou disque plein : l'enregistrement s'arrête, les fichiers déjà écrits
restent lisibles), `disk_almost_full { free_mb }` (moins de 2 Go libres pendant un
enregistrement, une fois), `recording_recovered { name }` (enregistrement interrompu remuxé au
démarrage, REC-06), `recording_not_recovered { name, reason }` (remuxage impossible, nouvel essai à
chaque démarrage tant que le fichier existe), `recordings_not_recovered { names }` (le même échec pour
plusieurs fichiers, en une seule alerte), `clip_too_short` (info :
moins de 3 s à sauvegarder, aucun clip ; pas de notification), `calibration_running` (info :
sauvegarde demandée pendant un calibrage, rien n'est sauvegardé ; notifiée comme un échec), `settings_unreadable { detail }`
(fichier de réglages impossible à lire : laissé intact, réglages par défaut en lecture seule),
`settings_unreadable_kept` (contenu illisible, mis de côté en `settings.json.bak`),
`settings_newer` (version plus récente, fichier laissé intact), `settings_dir_missing`,
`quota_deleted { count, size_mb }` (clips supprimés définitivement par le quota),
`quota_not_met { count, size_mb }` (clips du quota que Windows refuse de supprimer ; retirée dès
que le quota est tenu), `quota_not_applied { reason }` (journal des enregistrements ou index illisible :
aucun clip supprimé ; retirée dès que le quota s'applique), `quota_turned_off { quota_gb }` (le dossier
des clips dépasse le quota avec des clips jamais comptés ou absents de l'aperçu : il est désactivé, rien n'est supprimé ; retirée quand le quota
est réactivé ou le dossier changé de nouveau), `recordings_unreadable { reason }` (journal des enregistrements en cours
illisible au démarrage), `clip_not_listed { name, reason }` (clip enregistré mais absent de la
galerie ; rien si la bibliothèque charge ou a déjà sa propre alerte), `hotkeys_invalid { reason }`
(raccourcis enregistrés non valables, ceux par défaut les remplacent ; retirée quand de nouveaux sont
choisis ; une notification l'annonce aussi au lancement), `action_failed { action, reason }` (action demandée par un raccourci ou par la zone de
notification, ou par l'armement automatique ; retirée par la prochaine action réussie), `games_not_followed`
(Windows refuse le suivi du premier plan : le replay ne s'armera pas tout seul), `log_unavailable { detail }` (journal
impossible à écrire),
`clips_folder_unreachable { dir }`, `library_unreadable { detail }` (index SQLite illisible) et
`library_failed { detail }` (bibliothèque non chargée ou non mise à jour, rechargée toutes les 5 s ;
retirées par `alert_cleared` dès qu'un chargement réussit).
Erreurs du remplacement d'un clip par son extrait (v2.1) : `replace_in_use`, `replace_extract_in_use`,
`replace_extract_gone`, `replace_no_bin`,
`replace_incomplete`, `replace_original_aside { name }`, `replace_failed { detail }`, `replace_not_recycled`,
`replace_maybe_lost`. Une suppression ordinaire que la Corbeille refuse : `not_recycled`, ou
`no_recycle_bin` (lecteur sans Corbeille, fichier trop gros). Si le fichier a disparu sans que Windows confirme la
Corbeille : `clip_maybe_lost`, et le clip sort de la bibliothèque. Une suppression définitive refusée parce que
le fichier est ouvert ailleurs : `clip_in_use`. Ces raisons arrivent dans `clip_failed` ou `clips_failed`, qui
nomment le clip : un message par raison différente (v2.2).
Raisons (`reason`) d'une capture arrêtée : `video_capture_stopped` (fil de capture ou d'encodage terminé sans autre
cause), `video_encoder_stopped` (encodeur en erreur), `track_stopped` (fil d'une piste audio terminé),
`captured_window_closed` (fenêtre seulement : un écran débranché donne `video_capture_stopped` ou l'écran manquant),
`pc_was_asleep`.
Copie dans le presse-papiers, encore refusée après une demi-seconde d'essais (v2.1) : `clipboard_failed { detail }`.
La même, pour un fichier compressé qui reste à copier depuis la page Compression (v2.4) : `copy_kept { detail }`.
Clips glissés vers une autre appli, refusés par Windows (v2.2) : `drag_failed { detail }`.
Erreurs de compression (v1.2) : `not_a_video`, `target_too_small { min_mb }`, `over_target`,
`compress_cancelled`.
Erreurs de lecture d'une vidéo (lecteur, export, compression, calibrage, ondes) : `read_failed { detail }`,
`file_missing`, `not_a_video`. Lecteur natif, en plus : `clip_damaged` (images illisibles, son et images trop
éloignés), `playback_screen_lost { detail }` (carte graphique ou fenêtre perdue), `playback_stopped` (erreur
interne).
Paramètres : `replay_stopped`, `replay_arm_failed`, `replay_not_disarmed { reason }` (l'ordre de désarmer est
arrivé au moteur juste après le début d'un enregistrement ; retirée à la fin de celui-ci), `clip_save_failed { reason }`,
`clip_cut_short { reason }` (v1.2 : écriture d'un clip en cours interrompue, disque plein par
exemple, ou capture tombée en panne pendant le clip ; le début déjà écrit reste lisible) ;
`clip_too_short { seconds }` ; `capture_fallback_monitor { title }` ;
`encoder_reset { reason }` (avertissement : capture, encodage ou piste en panne, par exemple
après un redémarrage du pilote graphique ; le moteur ferme la capture puis la relance seul après 1, 2 puis
5 s, tampon de replay vide, et un enregistrement en cours reprend dans un nouveau fichier. L'état reste
`recording` pendant la relance : un arrêt demandé à ce moment est traité juste après. L'alerte est retirée dès
que la capture est revenue, même si le nouveau fichier est refusé ; après trois essais, elle est remplacée par
`recording_failed` si un enregistrement tournait, et par `replay_stopped` si le replay était armé. Une capture
qui retombe moins de 10 s après sa relance ne retrouve pas les essais déjà pris, sauf si l'utilisateur a arrêté
le replay ou changé de source entre-temps. Après une veille du PC (`pc_was_asleep`) plus longue que
le replay, l'alerte ne part que si un enregistrement ou un clip en cours a été coupé : les secondes d'avant
auraient quitté la mémoire de toute façon. Fenêtre capturée fermée (`captured_window_closed`) : les mêmes essais ont
lieu, car un jeu peut rouvrir sa fenêtre, mais rien n'est dit avant leur fin. Fenêtre revenue : `encoder_reset`, retirée
aussitôt ; sinon `replay_stopped`, avec `recording_failed` et `clip_cut_short` s'il y a lieu) ;
`replay_restarted` (avertissement : la capture est revenue et le replay continue sans les secondes d'avant, mais
l'enregistrement n'a pas pu reprendre ; retirée quand la capture s'arrête ou redémarre) ;
`capture_source_rate_limited { rate, fps }` (cadence de composition DWM sous le fps demandé
pendant 5 s, vérifiée chaque seconde par le fil d'encodage vidéo ; seules comptent les secondes
où Windows livre de nouvelles images, un écran immobile ne déclenche jamais l'alerte) ;
`capture_gpu_saturated` (au moins 10 % des images de chaque seconde encodées plus d'une période
en retard pendant 5 s : le jeu prend tout le GPU ; conseille de limiter ses fps) ;
`cpu_encoder_overloaded` (même mesure avec un encodeur CPU, ticks sautés compris : le processeur
ne suit pas ; conseille de baisser résolution ou fps) ;
`capture_exclusive_fullscreen` (aucune image nouvelle de Windows pendant 5 s alors qu'une appli
a la propriété exclusive de l'écran, `D3DKMTCheckExclusiveOwnership` ; paramètre `advice` :
`exclusive_fullscreen_advice` (plein écran fenêtré ou sans bordure) ou, si l'appli au premier
plan est `javaw.exe`/`java.exe`, `exclusive_fullscreen_advice_minecraft` (fenêtre agrandie ou
mod sans bordure)) ; `audio_device_changed
{ track, device }` ; `app_track_silent { track, app }` ; `audio_device_unavailable { track,
reason }` ; `hotkey_unavailable { keys }` ; `unsupported_windows_build` (au démarrage, si le build
de Windows est connu et inférieur à 20348).

Raccourci global : `global-hotkey` 0.11 ; `Alt+F10` →
`save_replay` (personnalisable avec la persistance des réglages).

## 7. Données sur le disque

| Quoi | Où |
|---|---|
| Réglages (`settings.json` : `{ schema_version, engine, feedback, hotkeys, player, theme, language, auto_arm, on_close, onboarded, … }`, format 4 si une carte graphique est imposée, sinon 3 ; noms de pistes par défaut à `null` ; contenu illisible → `.bak` + défauts ; lecture impossible → défauts sans écraser ; version plus récente → défauts sans écraser) | `%APPDATA%\com.palawi.palaclips\` |
| Journaux (`tracing` sans couleurs, filtre `warn,palaclips=info,palaclips_engine=info,palaclips_app_core=info` ou `RUST_LOG` ; un fichier `palaclips.AAAA-MM-JJ.log` par jour, 7 gardés ; les paniques y sont écrites) | `%LOCALAPPDATA%\com.palawi.palaclips\logs\` (ou `<dossier>\local\logs\`) |
| Index de la bibliothèque (SQLite, table `clips` : chemin, nom, jeu, type, date, taille, durée, pistes, miniature, favori, mixage ; table `missing_clips` : favori et mixage des clips introuvables, rendus à leur retour ; WAL) | `library.db` à côté de `settings.json` (`%APPDATA%\com.palawi.palaclips\`, ou `PALACLIPS_CONFIG_DIR`) ; le dossier des clips reste la source de vérité |
| Miniatures | `%LOCALAPPDATA%\com.palawi.palaclips\cache\` (miniatures : `thumbnails\<nom du clip>.jpg`, 480 px, dernière image clé, écrites à la sauvegarde) ; avec `PALACLIPS_CONFIG_DIR`, `<dossier>\local\cache\`, pour qu'aucun fichier de test ne sorte du dossier isolé |
| Vidéos compressées pour le presse-papiers | `copies\` du dossier de cache ci-dessus ; gardées tant que l'app tourne, car le presse-papiers ne contient que leur chemin, et supprimées au démarrage suivant |
| Buffer de replay sur disque | `%LOCALAPPDATA%\com.palawi.palaclips\replay\` (ou `<dossier>\local\replay\`), ou `<dossier choisi>\PalaClips replay\` |
| Migration (premier lancement après le passage des données sous l'identifiant de l'app, à chaque démarrage tant qu'il reste quelque chose à déplacer) | `settings.json`, `.bak`, `library.db` (+ `-wal`, `-shm`), `recordings.txt` de `%APPDATA%\PalaClips\`, puis `cache\` et `replay\` de `%LOCALAPPDATA%\PalaClips\`, déplacés vers les dossiers ci-dessus (`migrate::migrate_data`) ; un fichier déjà présent à l'arrivée n'est jamais écrasé ; chemins des miniatures réécrits dans `library.db` ; seuls ces fichiers et sous-dossiers bougent : un fichier inconnu reste en place, `%APPDATA%\PalaClips` est supprimé seulement s'il est vide, et `%LOCALAPPDATA%\PalaClips` (dossier d'installation) n'est jamais supprimé ni renommé. Jamais en mode isolé |
| Données des versions 1.x (`EBWebView\`, `cache\tracks\`) | supprimées au démarrage de `%LOCALAPPDATA%\com.palawi.palaclips\` (`migrate::remove_web_data`) |
| Installeur téléchargé par une mise à jour | `updates\` du dossier de cache ci-dessus |
| Clips | `Vidéos\PalaClips\<Jeu>\` (réglable) |
| Enregistrements en cours (`recordings.txt` : `PID<tab>chemin`, une ligne par fichier ouvert ; au démarrage, ceux d'un processus mort sont remuxés en MP4 classique) | à côté de `settings.json` |
| Programme (installateur NSIS par utilisateur) | `%LOCALAPPDATA%\PalaClips\` : `palaclips.exe` (remplace le `palaclips-app.exe` des versions 1.x), les 7 DLL FFmpeg (LGPL) à côté, `licenses\` (MIT de PalaClips, LGPL v3 et GPL v3 de FFmpeg, `THIRD-PARTY.txt` : version, compilation BtbN, liens vers le code source, DLL remplaçables). Page de licence = MIT + notice tiers. Un fichier impossible à remplacer arrête l'installation avec un message, et l'app est rouverte si elle tournait. L'entrée `Run` de `HKLM` laissée par une 1.x lancée en administrateur est reprise une fois dans `HKCU`, sauf si le Gestionnaire des tâches l'a désactivée. Désinstallation : retire le programme et l'entrée `Run` ; la case "Supprimer aussi les réglages, l'historique et les favoris de la galerie (jamais les clips)" efface `%APPDATA%\com.palawi.palaclips` et `%LOCALAPPDATA%\com.palawi.palaclips` (textes dans `crates/app/installer/texts/*.nsh`) ; le dossier des clips n'est jamais touché |

## 8. Légèreté

- Fenêtre détruite à la fermeture ; l'app reste dans la zone de notification, sauf si le réglage "À la
  fermeture de la fenêtre" (`Settings::on_close`) demande de quitter. `window::leave` décide, et une
  notification dit la première fois que l'app reste active (`closing.rs`). Quitter pendant un
  enregistrement, un clip en cours, un export ou une compression pose la question dans la fenêtre
  (`AppCore::quit_question`, `view/quit.rs`, `ui/quit-dialog.slint`), rouverte au besoin.
- Sondes (sessions audio, crêtes) arrêtées quand l'UI est fermée, sauf rattachement en attente.
- Pas de polling : notifications Windows (périphériques audio, fichiers). Exceptions bornées :
  une piste d'appli qui attend son appli cherche le processus chaque seconde (Toolhelp) ; une
  appli rattachée est suivie par son handle de processus (attente, pas de polling) ; la piste
  "Jeu" est réveillée par les événements de premier plan (`SetWinEventHook`) ; l'armement automatique
  aussi, et il vérifie toutes les 5 s le jeu qu'il suit, seulement tant qu'il en suit un.
