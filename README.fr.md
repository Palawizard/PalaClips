<p align="center">
  <img src="crates/app/icons/app-icon.svg" width="112" height="112" alt="Logo de PalaClips">
</p>

<h1 align="center">PalaClips</h1>

<p align="center">
  Replay instantané et enregistrement d'écran pour Windows, gratuit et open source,<br>
  avec une piste audio séparée pour chaque logiciel.
</p>

<p align="center">
  <a href="https://github.com/Palawizard/PalaClips/releases/latest"><img src="https://img.shields.io/github/v/release/Palawizard/PalaClips?label=version" alt="Dernière version"></a>
  <a href="https://github.com/Palawizard/PalaClips/releases"><img src="https://img.shields.io/github/downloads/Palawizard/PalaClips/total?label=t%C3%A9l%C3%A9chargements" alt="Téléchargements"></a>
  <a href="https://github.com/Palawizard/PalaClips/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Palawizard/PalaClips/ci.yml?branch=dev&label=CI" alt="État de la CI"></a>
  <img src="https://img.shields.io/badge/plateforme-Windows%2011-0078D4" alt="Plateforme : Windows 11">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Palawizard/PalaClips?label=licence" alt="Licence : MIT"></a>
</p>

<p align="center"><a href="README.md">English</a> · <strong>Français</strong></p>

PalaClips garde les derniers instants de ta partie en mémoire et les sauvegarde en clip d'un
raccourci, comme le replay instantané de NVIDIA ShadowPlay ou le tampon de relecture d'OBS.
Chaque clip contient **une piste audio par logiciel** (jeu, Discord, musique, navigateur,
micro) : au montage dans DaVinci Resolve, Premiere Pro ou tout logiciel multipiste, tu coupes
le vocal ou la musique sans toucher au jeu. Il est léger, n'injecte rien dans les jeux et
fonctionne avec les anti-triches comme Easy Anti-Cheat.

![Le lecteur de PalaClips : la vidéo, puis une ligne par piste audio avec sa forme d'onde](docs/screenshots/fr/player.png)

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [Captures d'écran](#captures-décran)
- [Configuration requise](#configuration-requise)
- [Installation](#installation)
- [Utilisation](#utilisation)
- [Questions fréquentes](#questions-fréquentes)
- [Feuille de route](#feuille-de-route)
- [Compiler depuis les sources](#compiler-depuis-les-sources)
- [Contribuer](#contribuer)
- [Licence](#licence)

## Fonctionnalités

- **Replay instantané** : les 5 dernières secondes à 60 dernières minutes restent en mémoire, ou
  sur le disque dans le dossier de ton choix. Un raccourci (`Alt+F10` par défaut) les
  sauvegarde sans quitter le jeu ; un son et une notification confirment. Il peut s'armer tout
  seul quand un jeu se lance, et te le dit.
- **Après l'appui** : le clip peut aussi continuer jusqu'à 10 min après le raccourci (par
  exemple 1 min avant + 10 s après) ; un nouvel appui le prolonge.
- **Enregistrement d'écran** (`Ctrl+Alt+F9`) en MP4 fragmenté, lisible même si le PC plante en
  cours de route, dans la qualité du replay ou dans la sienne (codec, qualité, images par
  seconde, résolution) ; le replay continue et reste sauvegardable pendant l'enregistrement.
- **Estimation de la taille** pendant le réglage : Mo par minute, taille d'un clip, et Mo par
  minute et par heure d'enregistrement.
- **Pistes audio séparées** : piste 1 = mix complet, piste 2 = micro, puis une piste par appli
  choisie (Discord, Spotify, navigateur...), sans maximum, et une piste "Jeu" qui suit le jeu
  au premier plan. Chaque piste porte son nom dans le fichier.
- **Détection du jeu corrigeable** : les jeux en plein écran et ceux installés par Steam, même en
  mode fenêtré, sont reconnus. Classe une appli comme jeu, ou ignore celle qui n'en est pas un, et les clips ont le
  bon nom et la bonne piste Jeu.
- **Encodage matériel** par la carte graphique (NVIDIA NVENC, AMD AMF, Intel Quick Sync) en
  H.264, HEVC ou AV1, à fps constant jusqu'à 240 i/s, écrans HDR pris en charge. Avec deux
  cartes graphiques, choisis celle qui capture et encode. Sans encodeur matériel,
  **encodage par le processeur** en H.264 ou AV1.
- **Capture d'un écran ou d'une fenêtre** par Windows Graphics Capture ; une fenêtre est
  retrouvée par le nom de son programme après un redémarrage.
- **Galerie de clips** avec un lecteur multipiste : écoute piste par piste (muet, solo,
  volume, retenus par clip ; Mix complet coupé à l'ouverture pour ne rien entendre en double),
  plein écran, déplacement fluide même sur un long clip HEVC, découpe à la souris ou en tapant
  les temps, export à côté de l'original ou à sa place, copie du fichier pour le coller dans Discord.
- **Assemblage** de plusieurs clips bout à bout dans un nouveau fichier, sans réencodage et avec
  toutes les pistes audio, quand ils ont les mêmes réglages vidéo et audio.
- **Glisser-déposer** d'un ou de plusieurs clips de la galerie vers Discord, un dossier ou une autre
  application.
- **Compression à une taille cible** : 20 Mo pour Discord, 50 Mo pour Nitro Basic, 1 Go pour Nitro, ou une taille
  libre ; résolution et images par seconde choisies selon la taille, taille finale vérifiée.
  Depuis la galerie (un ou plusieurs clips), le lecteur ou par glisser-déposer depuis
  l'Explorateur. Dans le lecteur, *Compresser et copier* met le résultat directement dans le presse-papiers.
- **Copier pour Discord** en un clic, sur n'importe quel clip de la galerie : PalaClips le compresse à la limite de
  ton compte Discord (demandée au premier lancement), puis le copie. Colle-le dans la conversation avec Ctrl+V.
- **Léger** : vit dans la zone de notification ; fenêtre fermée, il ne reste qu'un petit
  processus.
- **Respect de la vie privée** : aucun compte, aucune télémétrie, aucune injection dans les
  jeux.
- **Mises à jour automatiques**, vérifiées par une signature avant l'installation.
- Interface en français, en anglais, en espagnol et en chinois simplifié.

## Captures d'écran

| Galerie | Sources audio |
|---|---|
| ![La galerie, clips classés par jour](docs/screenshots/fr/gallery.png) | ![Page Audio : une piste par appli, avec vumètre](docs/screenshots/fr/audio-sources.png) |

| Compression | Premier lancement |
|---|---|
| ![La page Compression : taille cible, codec, file d'attente avec le plan de chaque clip](docs/screenshots/fr/compress.png) | ![Premier lancement, question de la durée du replay](docs/screenshots/fr/first-launch.png) |

| Replay et qualité |
|---|
| ![Replay et qualité : un onglet Replay, un onglet Enregistrement, une estimation de taille et une section Avancé](docs/screenshots/fr/replay-quality.png) |

## Configuration requise

- Windows 11. Windows 10 n'est pas pris en charge : la capture du son par appli demande le
  build 20348 ou plus récent.
- Une carte graphique avec un encodeur vidéo matériel (NVIDIA, AMD ou Intel) conseillée. Sans
  elle, PalaClips encode sur le processeur, ce qui coûte du CPU en jeu (voir les questions
  fréquentes).

## Installation

1. Télécharge `PalaClips_x.y.z_x64-setup.exe` dans la
   [dernière version](https://github.com/Palawizard/PalaClips/releases/latest) et lance-le.
   L'installation se fait pour ton compte, sans droits administrateur.
2. **SmartScreen** : l'installeur n'est pas signé par un certificat payant, donc Windows peut
   afficher "Windows a protégé votre ordinateur". Clique sur *Informations complémentaires*,
   puis sur *Exécuter quand même*.
3. Au premier lancement, PalaClips vérifie la machine, puis pose quelques questions, une à
   la fois : l'écran, le micro, le contenu de la piste 1, la durée du replay et où le
   garder, le dossier des clips, ton abonnement Discord et le raccourci. Un récapitulatif
   permet de changer chaque réponse, puis tu sauvegardes un vrai clip de test. Tu peux le
   passer : les réglages par défaut fonctionnent tels quels.

**Mises à jour** : PalaClips cherche les nouvelles versions sur GitHub et les installe après
vérification de leur signature, avec les notes de version.

**Désinstallation** : Paramètres Windows → Applications. Tes clips ne sont jamais supprimés ;
une case facultative efface aussi les réglages et l'historique de la galerie.

## Utilisation

| Action | Raccourci par défaut |
|---|---|
| Sauvegarder le replay | `Alt+F10` |
| Armer ou désarmer le replay | `Ctrl+Alt+F10` |
| Démarrer ou arrêter un enregistrement | `Ctrl+Alt+F9` |

Les raccourcis se changent dans Réglages → Raccourcis. Les clips vont dans
`Vidéos\PalaClips\<jeu>\`, un sous-dossier par jeu.

## Questions fréquentes

**La vidéo est figée alors que le jeu tourne.** Le jeu est en *plein écran exclusif* : dans ce
mode, Windows ne transmet plus l'image aux logiciels de capture. PalaClips le détecte et
affiche une alerte. Passe le jeu en *plein écran fenêtré* (ou *fenêtre sans bordure*) dans
ses options d'affichage. La plupart des jeux récents utilisent déjà ce mode.

**Minecraft Java en plein écran (F11).** F11 met Minecraft Java en plein écran exclusif, et la
vidéo reste figée (PalaClips affiche une alerte ; le réglage NVIDIA "Méthode de présentation
Vulkan/OpenGL" n'a rien changé dans notre essai). Joue plutôt en fenêtre agrandie, ou installe
un mod de plein écran sans bordure comme Borderless Fullscreen (Fabric) : les deux se
capturent normalement.

**Un clip porte le nom d'une autre appli, ou la piste Jeu enregistre la mauvaise.** PalaClips
prend pour un jeu l'appli dont la fenêtre couvre tout l'écran, ou un programme rangé dans le dossier
d'un jeu Steam, et certains outils sont dans ce cas.
Dans Réglages → Jeux, classe l'outil en *Ignorée*, ou ton jeu en *Jeu* : aucune appli non
classée ne le remplace tant qu'il tourne. Certaines applis du Microsoft Store ne sont pas
reconnues, même classées en *Jeu*.

**Est-ce compatible avec les anti-triches ?** PalaClips n'injecte rien dans les jeux. Il
utilise seulement les API de capture de Windows (Windows Graphics Capture pour l'image,
WASAPI pour le son). Il a été testé avec Fortnite (Easy Anti-Cheat).

**Le jeu perd des fps quand la carte graphique est à fond.** Par défaut, le jeu a la priorité :
si le GPU est saturé, c'est la vidéo qui peut saccader, et une alerte le signale. Dans
Réglages → Replay et qualité → Avancé, "Quand le GPU est à fond" → *Priorité à la capture*
rend la vidéo fluide, mais le jeu perd environ 7 % de fps. Limiter les fps du jeu laisse aussi de la
marge.

**Quelle carte graphique choisir ?** Réglages → Matériel indique la carte qui pilote
chaque écran, celle qui capture et le périphérique qui encode. Avec plusieurs écrans,
chacun est listé par son nom et "En capture" marque celui qui contient la plus grande partie
de la fenêtre capturée.
Déplacer la fenêtre conserve l'encodeur en cours. Le mode automatique réévalue le choix
à la prochaine capture. Le jeu peut utiliser une autre carte. Le transfert des images
entre deux cartes peut augmenter le trafic mémoire et la latence.

Au démarrage de la capture, le mode automatique essaie en priorité la carte de cet écran.
Si l'écran est inconnu ou si la carte refuse la vidéo demandée, PalaClips reprend son
choix habituel, la carte par défaut de Windows puis le processeur si nécessaire. Si la carte
par défaut n'a pas le codec choisi et qu'une autre carte l'a, c'est cette autre carte qui
capture et encode. Tu peux toujours imposer une carte pour la capture et l'encodage. En mode logiciel, la carte par
défaut capture et le processeur encode.

Le tableau indique le sous-échantillonnage et la profondeur de couleur des images de test
encodées puis décodées pour chaque codec du périphérique choisi. Un astérisque indique
que les limites de largeur et de hauteur ont été vérifiées séparément uniquement.
"Inconnu" ou un tiret indique une limite qui n'a pas été trouvée. *Lancer le test* refait la
mesure. Le test sollicite le GPU ou le processeur quelques secondes : pendant le replay ou un
enregistrement, il attend ce bouton. Une seule image ne garantit pas une cadence soutenue.
Le replay et l'enregistrement restent en 4:2:0 sur 8 bits avec leurs propres limites de taille.

Choisis ici le codec du replay et, si *Comme le replay* est désactivé, celui de
l'enregistrement. Un changement de carte remplace les codecs incompatibles par le
premier format disponible.
La résolution et la cadence choisies sont testées à la sauvegarde. Changer la carte ou le codec
du replay redémarre un replay armé et vide le tampon. Changer celui de l'enregistrement ne le
fait pas. Relance l'appli après avoir ajouté ou remplacé une carte graphique dans le PC.
Si la carte choisie manque, sélectionne un autre encodeur. Avant de revenir à une ancienne
version, applique le mode automatique ou logiciel pour qu'elle puisse relire les réglages.

**Enregistrer dans une autre qualité que le replay.** Pendant un tel enregistrement, un 2e
encodage tourne sur la carte graphique. Mesuré sur une RTX 4070 Super dans Fortnite : aucune
perte mesurable quand le 2e flux est plus léger (par exemple replay en 1440p60 et
enregistrement en 1080p30) ; environ 5 % de fps avec deux flux 1440p60 complets. Avec *Comme le
replay*, rien de plus ne tourne.

**Combien de pistes d'applis puis-je ajouter ?** Autant que tu veux. Chacune coûte environ 5 %
d'un cœur du processeur, 1,4 Mo de mémoire et jusqu'à 1,4 Mo par minute de clip ; la page Audio
le dit au-delà de 12. Un clip de 26 pistes se lit, se découpe, s'exporte et se compresse
normalement.

**Mon PC n'a pas d'encodeur vidéo sur la carte graphique.** PalaClips encode alors sur le
processeur : en H.264 par l'encodeur intégré à Windows, ou en AV1 par SVT-AV1. Le premier
lancement le signale et passe en 1080p à 30 i/s. Compte environ un cœur du processeur en
1080p30 ; un jeu déjà limité par le processeur perd des fps. Mesuré sur un i5-13600KF dans
Fortnite plafonné à 225 i/s : aucune perte de fps moyenne, mais les 1 % d'images les plus lentes
baissent de 3 à 5 % (rien avec la carte graphique). L'encodeur prend aussi de la mémoire :
environ 170 Mo en 1080p (90 Mo en 720p) en H.264, 150 Mo en AV1 ; Réglages → Replay et qualité
l'ajoute à l'estimation. Réglages → Matériel →
*Encodeur* permet aussi de forcer la carte graphique ou le processeur. Si une alerte dit que le
processeur n'arrive pas à suivre, baisse la résolution ou les images par seconde (720p30 est le
plus léger). 

**Windows en édition "N" ou "KN" (Europe, Corée).** Ces éditions n'ont pas Media Foundation :
l'encodeur H.264 de Windows manque tant que le Media Feature Pack n'est pas installé
(Paramètres → Applications → Fonctionnalités facultatives). Sans lui, PalaClips passe tout seul
en AV1 sur le processeur ; installe le pack pour retrouver le H.264.

**Mon micro est aussi dans la piste 1.** C'est le réglage "Aussi dans Mix complet"
(page Audio), pour qu'un clip soit prêt à partager tel quel. Ta voix garde de toute
façon sa propre piste.

**La piste 1 ne contient pas les notifications ni la musique.** Par défaut, la piste 1 est la
somme des pistes choisies. Active "Audio du bureau" (page Audio) pour qu'elle contienne
tout ce que tu entends.

**Les sons de PalaClips finissent-ils dans mes clips ?** Non. En "Audio du bureau", la source
"Tous les sons sauf PalaClips" (par défaut) laisse de côté le carillon et les sons
d'enregistrement. Si tu choisis une sortie précise, la piste 1 enregistre tout ce qui y passe,
sons de PalaClips compris.

**Mémoire ou disque pour le replay ?** En mémoire, rien n'est écrit sur le disque tant que tu
ne sauvegardes pas, mais le replay occupe de la RAM (environ 320 Mo pour une minute en 1440p ;
l'estimation s'affiche dans Réglages → Replay et qualité). Sur le disque, la RAM reste libre
mais le replay s'écrit en continu ; c'est le bon choix pour les longues durées.

**Comment ouvrir les pistes dans DaVinci Resolve ?** Importe le clip : chaque piste audio
arrive séparément, avec son nom, déjà synchronisée avec la vidéo. Garde le codec audio sur AAC,
le choix par défaut, pour la meilleure compatibilité.

**Quelque chose ne marche pas.** Réglages → Général → Diagnostic → *Exporter...* crée un zip
avec les journaux, les réglages et les infos système. Le chemin de ton profil, le nom du PC et
le nom de ton compte y sont masqués ; *Ouvrir le zip* te montre ce que tu envoies. Joins-le à
une [issue GitHub](https://github.com/Palawizard/PalaClips/issues).

## Feuille de route

Compatibilité sur plus de systèmes, marqueurs, compression et autres pistes : voir la
[feuille de route](ROADMAP.fr.md). Les changements entre versions sont dans les
[releases](https://github.com/Palawizard/PalaClips/releases) et dans le
[journal des modifications](CHANGELOG.md).

## Compiler depuis les sources

Prérequis : Windows 11, [Rust](https://rustup.rs) (toolchain MSVC), Visual Studio Build Tools
(C++), LLVM (`winget install LLVM.LLVM`), Node.js 20.19 ou plus récent, PowerShell 7 (`pwsh`).

```powershell
git clone https://github.com/Palawizard/PalaClips.git
cd PalaClips
pwsh scripts/check-env.ps1
pwsh scripts/fetch-ffmpeg.ps1
cargo run --release -p palaclips
```

`check-env.ps1` vérifie la machine et `fetch-ffmpeg.ps1` télécharge les bibliothèques FFmpeg
LGPL dans `third_party/`. Le banc de test du moteur se lance avec
`cargo run -p palaclips-cli -- info`.

Technologies : Rust, avec Windows Graphics Capture, WASAPI, FFmpeg et une interface
[Slint](https://slint.dev).

| Fichier | Contenu |
|---|---|
| [`docs/SPEC.md`](docs/SPEC.md) | Tout ce que contient la V1 |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Modules, threads, événements, données |

## Contribuer

Les signalements de bugs et les idées sont les bienvenus dans les
[issues](https://github.com/Palawizard/PalaClips/issues) ; pour un bug, joins le zip de
diagnostic. Les pull requests visent la branche `dev` et suivent les
[Conventional Commits](https://www.conventionalcommits.org/fr/v1.0.0/). Avant d'en ouvrir une,
lance `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`
et `cargo test --workspace`.

## Licence

[MIT](LICENSE). PalaClips utilise [FFmpeg](https://ffmpeg.org) (LGPL) en bibliothèques
dynamiques ; les licences sont installées avec l'application. Construit avec
[Slint](https://slint.dev).
