# Feuille de route

[English](ROADMAP.md) · **Français**

La version 1.0.0 est la première version publique : tout ce qu'elle contient est dans le
[README](README.fr.md). Cette page dit ce qui vient ensuite. Rien n'y a de date, et l'ordre peut
changer selon les retours (les [issues](https://github.com/Palawizard/PalaClips/issues) sont
bienvenues).

## 1. Compatibilité testée sur plus de systèmes

Jusqu'ici, PalaClips a été testé sur un PC (Windows 11, NVIDIA RTX 4070 Super, écran 1440p
240 Hz et deux autres écrans), sur un PC portable (Intel UHD Graphics et RTX 4060) et dans une
machine virtuelle Windows 11 sans carte graphique. Ensuite :

- Cartes graphiques AMD (AMF) : un utilisateur enregistre avec la sienne
  ([#160](https://github.com/Palawizard/PalaClips/issues/160)), et la correction du débit de la 2.2.0 reste
  à mesurer sur une de ces cartes.
- Puces graphiques Intel (Quick Sync) : H.264 et HEVC marchent sur ce portable. Restent un jeu
  enregistré de cette façon et les cartes Intel Arc.
- PC à deux puces graphiques (intégrée et dédiée) : la 2.3.0 essaie d'abord celle de l'écran capturé, et la
  2.3.1 passe sur l'autre si elle seule a le codec choisi. Reste la mesure du gain dans un vrai jeu.
- Jeux Steam en fenêtre : reconnus depuis la 2.3.0, essayés avec un programme de test. Restent de vrais jeux.
- Autres versions de Windows 11 et Windows Server 2022 ; mise à l'échelle de 100 à 200 %.
- Plus d'anti-triches : testé avec Easy Anti-Cheat (Fortnite) ; BattlEye et Vanguard à essayer.
- Plus de configurations audio : casques Bluetooth, interfaces audio USB, périphériques virtuels.

## 2. Windows 10 (2004 et après)

PalaClips demande aujourd'hui Windows 11. Windows 10 version 2004 (build 19041) et après
pourrait marcher :

- La capture du son par appli n'est pas documentée officiellement avant Windows 11, mais elle
  marche déjà dès la build 19041 : OBS (avec le plugin win-capture-audio) et GStreamer s'en
  servent.
- La bordure jaune que Windows dessine autour d'un écran capturé ne pourra probablement pas être
  masquée sous Windows 10.
- Le test demande une vraie machine Windows 10. Depuis l'encodage par le processeur (1.1.0),
  une machine virtuelle sans carte graphique peut aussi servir.

## 3. Marqueurs

- Un raccourci pour poser un marqueur pendant l'enregistrement ou pendant que le replay tourne.
- Les marqueurs affichés sur la barre du lecteur, pour y aller directement.
- Export vers DaVinci Resolve en EDL de marqueurs, pour les retrouver sur la timeline de montage.

## 4. Autres pistes, à décider

- Signer l'installeur (Authenticode) pour que Windows SmartScreen n'avertisse plus.
- D'autres langues que le français, l'anglais, l'espagnol et le chinois simplifié.
- Vérifications sur la durée : mémoire après des centaines de sauvegardes, sessions de
  plusieurs heures.

## Fait

- **Version 2.4.0** : *Copier pour Discord*, sur chaque clip, le compresse à la limite du compte Discord choisi au
  premier lancement, puis le copie.
- **Version 2.3.1** : la carte et le nom de chaque écran sont affichés, "En capture" suit la fenêtre d'un écran à
  l'autre, et un codec absent de la carte par défaut s'encode sur l'autre carte.
- **Version 2.3.0** : un jeu Steam est reconnu en mode fenêtré ; en automatique, la carte graphique de l'écran
  capturé passe en premier.
- **Version 2.2.0** : les clips s'assemblent sans réencodage, se glissent vers une autre application et se
  traitent à plusieurs ; l'état du replay se voit sur toutes les pages ; Replay et qualité ne montre que les
  réglages courants, les autres sont sous *Avancé* ; la carte graphique qui capture et encode se choisit ;
  interface et installeur en chinois simplifié.
- **Version 2.1.0** : les échecs ont un son à part et une notification ; le replay peut s'armer quand
  un jeu se lance ; le lecteur gagne le plein écran, les temps de découpe au clavier, un zoom,
  *Remplacer l'original* et *Compresser et copier* ; le dossier du tampon sur disque et le codec
  audio (AAC ou Opus) se choisissent ; l'installeur a l'anglais comme langue de repli et les
  journaux sont en anglais.
- **Version 2.0.0** : l'interface est réécrite en natif, sans WebView2, et prend beaucoup moins de
  mémoire ; interface et installeur en espagnol ; la piste Jeu peut suivre une appli choisie ;
  le débit audio se règle ; F1 à F11 servent aussi seules de raccourcis.
- **Version 1.3.0** : l'enregistrement peut avoir sa propre qualité pendant que le replay
  continue ; Replay & qualité estime la taille des clips et des enregistrements ; plus de
  maximum de pistes d'applis ; les changements de réglages se voient tout de suite partout.
- **Version 1.2.0** : Capture et Audio sont des pages à part entière dans la barre latérale, avec
  un avertissement quand on quitte une page avec un changement pas encore appliqué ; le clip peut
  continuer jusqu'à 10 min après le raccourci (un nouvel appui le prolonge) ; les vidéos se
  compressent à une taille cible (20 Mo Discord, 50 / 500 Mo Nitro ou une taille libre) depuis la
  page Compression, la galerie, le lecteur ou par glisser-déposer depuis l'Explorateur.
- **Encodage par le processeur (1.1.0)** : sans encodeur matériel qui marche, PalaClips encode
  sur le processeur, en H.264 par l'encodeur intégré à Windows ou en AV1 par SVT-AV1, avec un
  avertissement sur la charge en jeu. Le choix se fait dans Réglages → Matériel → Encodeur.
