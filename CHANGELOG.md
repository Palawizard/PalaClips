# Changelog

Format : [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions
[SemVer](https://semver.org/lang/fr/).

## [Non publié]

## [2.4.0] - 2027-01-02

### Ajouté
- "Copier pour Discord" : un bouton au survol d'un clip et une ligne du clic droit, dans la Galerie et dans
  "Derniers clips". Le clip est compressé à la taille que ton compte Discord accepte, puis copié : il reste à
  le coller avec Ctrl+V. Un clip déjà assez petit, dont le son n'a pas été réglé dans le lecteur, est copié
  sans être réencodé. L'avancement s'affiche en bas de la page, avec un bouton pour annuler.
- Le premier lancement demande si tu as Discord Nitro : 20 Mo sans Nitro, 50 Mo avec Nitro Basic, 1 Go avec
  Nitro. Le choix se change dans Réglages → Lecture et galerie. Après une mise à jour, c'est "Sans Nitro".

### Modifié
- Fenêtre fermée ou réduite : un clip compressé et copié est annoncé dès qu'il peut être collé, sans attendre
  la fin des autres compressions.
- Clip compressé que le presse-papiers refuse : le message dit de le copier depuis la page Compression, sans
  refaire la compression.

### Corrigé
- Petite fenêtre : un clic droit à mi-hauteur montre toutes les lignes du menu, au lieu d'en cacher la fin.

## [2.3.1] - 2026-12-30

### Modifié
- Réglages → Matériel : avec plusieurs écrans, la page donne le nom et la carte de chacun, et "En capture"
  suit la fenêtre capturée quand elle change d'écran. Le mode automatique tient compte de l'écran de la
  fenêtre dès le choix des codecs. Code de @Well2333 (#209).
- Encodeur sur Automatique : un codec que la carte par défaut n'a pas, mais qu'une autre carte fait, peut être
  choisi. Le replay s'arme alors sur cette autre carte, quel que soit l'écran où se trouve la fenêtre.

## [2.3.0] - 2026-12-28

### Ajouté
- Un jeu installé par Steam est reconnu même en mode fenêtré : piste Jeu, armement automatique et nom des
  clips. Une appli Steam qui n'est pas un jeu s'ignore dans Réglages → Jeux. Idée de @Well2333 (#201).

### Modifié
- Réglages → Matériel indique quelles cartes pilotent l'écran, capturent et encodent.
  Un avertissement signale le coût possible d'un transfert entre cartes. Le mode
  automatique essaie d'abord la carte de l'écran, sans modifier un choix manuel.
  Code de @Well2333 (#203).
- Réglages → Matériel, en mode automatique : quand aucune carte ne fait à la fois le codec du replay et celui de
  l'enregistrement, le codec est grisé et la raison s'affiche. Si la carte de l'écran n'est pas celle par défaut,
  qu'elle refuse le replay et que le processeur prend le relais, une alerte le dit.

### Corrigé
- Panneau Performances : la part du processeur ne dépasse plus 100 %.
- Enregistrement dans une autre qualité que le replay, encodeur sur Automatique : quand la carte graphique
  encode le replay et que le processeur prend l'enregistrement, l'alerte ne manque plus.
- Piste d'une application : quand l'application se ferme, la piste ne se rattache plus à elle en boucle
  pendant une demi-seconde.

## [2.2.0] - 2026-12-26

### Ajouté
- Réglages → Matériel permet de choisir la carte qui capture et encode le replay et les
  enregistrements, ou l'encodage logiciel. Le tableau indique la chroma, la profondeur de
  couleur et les dimensions mesurées par encodeur à partir d'images de test. Code de @Well2333 (#196).
- Armement automatique : une notification "Replay armé" nomme le jeu et un son court l'annonce quand le replay
  s'arme tout seul. Rien au désarmement. Les deux suivent les réglages de confirmation (#173).
- État du replay (armé, désarmé, arrêté sur erreur) ou de l'enregistrement en bas de la barre latérale, sur toutes les pages (#173).
- Boutons latéraux de la souris : Précédent sort du plein écran, ferme le clip, puis revient à la page d'avant ;
  Suivant refait le chemin et rouvre le clip. Des changements non appliqués posent la même question qu'un clic
  dans la barre latérale (#173).
- Galerie : "Assembler" met plusieurs clips sélectionnés bout à bout dans un nouveau fichier, sans
  réencodage et avec toutes leurs pistes. L'ordre se change avant de lancer et les originaux restent. Des
  clips trop différents (codec, taille, images par seconde, pistes...) sont refusés avec la raison. Adapté
  du code de JosueMeserom (#160).
- Galerie : une case au survol de chaque carte sélectionne plusieurs clips. La barre qui s'affiche alors en
  bas permet de tout sélectionner, copier, mettre en favoris, compresser, assembler ou jeter la sélection.
- Galerie : une carte, ou toute la sélection, se glisse vers Discord, un dossier ou une autre application,
  qui en reçoit une copie. Une carte de "Derniers clips", sur la page État, aussi.
- Interface et installeur en chinois simplifié, d'office sur un Windows dans cette langue ou au choix dans
  Réglages → Général. Traduction de @Well2333 (#190).

### Modifié
- Lecteur : "Remplacer" est un bouton à côté d'"Exporter", à la place de la case des options. Il demande
  d'abord confirmation, avec le nom du fichier qui va à la Corbeille. "Ne plus demander" coupe la
  question, et Réglages → Lecture et galerie la fait revenir (#173).
- Réglages → Replay et qualité : deux onglets, Replay et Enregistrement, avec les réglages courants. Le reste
  est sous "Avancé", replié, qui nomme les réglages changés. Aucun réglage n'a été retiré. Plusieurs ont un nom
  plus simple : "Tampon" devient "Replay gardé", "Intervalle d'images clés" devient "Écart entre points de coupe".
- L'encodeur et les codecs quittent Réglages → Replay et qualité pour la section Matériel, et "Processeur"
  devient "Logiciel · CPU". Une version plus ancienne ne relit pas les réglages tant qu'une carte précise est
  choisie : remets le mode automatique ou logiciel avant d'y revenir (#196).
- Réglages : un repère marque ceux qui redémarrent le replay armé. Chaque section a son bouton
  "Valeurs par défaut...", "Général" est classé par sujet, et la lecture et la galerie ont leur section.
  Les réglages de l'ancienne section "Enregistrement" sont dans l'onglet Enregistrement de Replay et qualité.
- Page Audio : le décalage et le gain d'une piste sont derrière un bouton. Ils restent affichés s'ils ne sont
  pas à zéro. Le calibrage est sous les pistes, et son conseil sur Voicemeeter ne s'affiche que si une
  application de ce genre tourne.
- Compression : la page dit où ira le fichier avant de lancer, et la taille "Nitro" passe de 500 Mo à 1 Go,
  la nouvelle limite de Discord.
- Page Capture : les options sont sous les écrans et les fenêtres.
- Premier lancement : le replay ne s'arme plus tout seul au démarrage tant que l'assistant n'est ni terminé ni
  passé. Le micro n'est donc plus capturé avant la réponse à la question du son.
- "Montrer" et "Ouvrir le dossier" s'appellent partout "Ouvrir l'emplacement".
- Page État : une alerte tient sur une ligne, avec un bouton vers le réglage quand il y en a un pour la
  corriger. Un chevron ouvre le texte entier, et "Tout masquer" retire toutes les alertes. Avec trois alertes, les pistes restent
  visibles dans la plus petite fenêtre.
- Messages d'alerte plus courts.
- Replay armé : la pastille est pleine, de la couleur du texte. Le rouge ne sert plus qu'à un enregistrement
  en cours.
- Page État : un clic droit sur un des derniers clips l'ouvre, le copie, le compresse ou le montre dans son
  dossier, Ctrl+C copie le fichier, et "Voir tout" mène à la galerie. Dans une grande fenêtre, les derniers
  clips s'affichent sur deux colonnes.
- Page État : le temps et la taille d'un enregistrement ne s'affichent que quand il tourne, et la mémoire
  prise par le replay n'est plus que dans Performances.

### Corrigé
- Cartes AMD : le débit réglé est maintenant imposé à l'encodeur. Un utilisateur relevait 51 à 59 Mb/s pour 50
  réglés (#160). Le changement n'a pas encore été mesuré sur une carte AMD. En H.264 au-dessus de 100 Mb/s, la
  limite que donne AMD, rien ne change.
- Galerie : un clic sur la pastille Lecture lit le clip, un clic ailleurs sur la carte le sélectionne.
- Galerie : le tri et les raccourcis restent visibles pendant une sélection. Les messages s'affichent un par
  un en bas de la page et ne déplacent plus les clips.
- Galerie : le titre d'un clip prend toute la largeur de la carte, l'étoile reste au bord, et les noms des
  pistes s'affichent au survol de leurs couleurs.
- Un clip rangé hors d'un dossier de jeu ne s'affiche plus comme un clip du jeu "Clip", et la page État
  montre le nom d'un clip renommé.
- Fermer le jeu dont la fenêtre est capturée donne une seule notification, sans son d'échec, au lieu de deux.
- Désarmer le replay pendant un enregistrement n'arrête plus l'enregistrement : le bouton est grisé avec la
  raison, et le raccourci affiche un message.
- Un raccourci déjà pris par une autre application est annoncé par une notification au lancement.
- Galerie : sur un disque sans Corbeille, un clip n'est plus supprimé définitivement sans prévenir. Une
  question le dit d'abord, et le clip reste si la réponse est non.
- Un clip que Windows retire du dossier sans confirmer sa mise à la Corbeille sort de la galerie, et un
  message donne son nom.
- Quand plusieurs clips ne peuvent pas être supprimés ou mis en favoris pour des raisons différentes, la
  première est donnée sur place et les autres dans les alertes de la page État.
- Un export ou une compression qui remplirait le disque est refusé avant d'écrire le fichier, et le message dit
  combien d'espace il manque et sur quel disque. 300 Mo y restent toujours libres.
- Renommer un clip ouvert dans une autre application dit lequel et pourquoi.
- Réinitialiser les réglages d'un PC sans encodeur matériel garde une taille et une cadence que le processeur
  peut suivre.
- Un raccourci enregistré qui n'est plus valable est annoncé par une notification au lancement.
- Glisser un clip : un échec est affiché même si la fenêtre s'est fermée entre-temps.
- Débrancher l'écran capturé n'est plus annoncé comme la fermeture d'une fenêtre.
- Installer une mise à jour est refusé pendant un clip, un export, un assemblage ou une compression, comme
  pendant un enregistrement, et un message dit pourquoi.
- Sur un Windows qui n'est pas en chinois, des caractères chinois simplifiés d'un nom de clip, d'application ou de
  fenêtre restaient blancs (#190).

## [2.1.0] - 2026-12-25

### Ajouté
- Réglages → Général : "Armer quand un jeu se lance", désactivé par défaut. Le replay s'arme quand un jeu
  passe au premier plan et se désarme une minute après sa fermeture ; le délai se choisit (#173).
- Réglages → Replay & qualité : le dossier du tampon se choisit quand le tampon est sur le disque. PalaClips
  y crée son propre sous-dossier et n'efface rien d'autre. Si le dossier a disparu au moment d'armer, le
  dossier par défaut sert à sa place et une alerte le dit (#182).
- Réglages → Replay & qualité → Commun : "Codec audio", AAC (par défaut) ou Opus, pour les clips et les
  enregistrements. Une découpe garde l'Opus tel quel ; un mixage en une piste et une compression qui
  réencode écrivent de l'AAC. Adapté du code de JosueMeserom (#160).
- Notifications : un clic sur celle d'un clip l'ouvre dans le lecteur, et son bouton "Copier" met le
  fichier dans le presse-papiers. Un clic sur celle d'un échec ouvre la page État, ou la page Compression
  si c'est une copie que le presse-papiers a refusée.
- Notifications : la fin d'un export ou d'une compression est signalée quand la fenêtre est fermée ou
  réduite.
- Zone de notification : l'icône et son infobulle disent si le replay est armé, avec sa durée, ou
  désarmé. Le menu montre les raccourcis, grise ce qui est impossible et ouvre le dossier des clips.
- Réglages → Général : "À la fermeture de la fenêtre", pour garder PalaClips en arrière-plan (par défaut)
  ou le quitter. La première fois que la fenêtre se ferme, une notification dit que l'app reste active.
- Lecteur : plein écran avec F, un double-clic sur la vidéo ou un bouton. Les commandes s'effacent pendant
  la lecture et reviennent dès que la souris bouge.
- Lecteur : le début et la fin de la découpe se tapent au clavier, au centième de seconde.
- Lecteur : après un export, l'extrait s'ouvre à la place du clip. "Revenir à l'original" rend le clip avec
  sa découpe et ses options (#173).
- Lecteur : "Remplacer l'original", dans les options d'export. L'extrait prend le nom, la date et le favori
  du clip, et l'ancien fichier va à la Corbeille. Si Windows ne peut pas l'y mettre, ou s'il manque une
  partie de l'extrait, le clip reste en place et le quota ne l'efface pas avant le prochain démarrage.
  Après un remplacement, les vidéos de ce clip préparées dans la page Compression quittent la file (#173).
- Lecteur : le bouton "Compresser" ouvre un menu. "Compresser et copier" met la vidéo compressée dans le
  presse-papiers sans rien ajouter au dossier des clips ; "Compresser et enregistrer" l'écrit à côté du
  clip. Le lecteur reste ouvert et montre l'avancement. "Autres réglages" ouvre la page Compression.
- Lecteur : zoom sur la barre de lecture et les ondes, jusqu'à une seconde, avec les boutons de la barre
  des pistes ou la molette. Sur les ondes, Ctrl+molette zoome ; Maj+molette fait défiler.
- Lecteur : volume général, retenu d'un clip à l'autre et sans effet sur l'export, avec un bouton pour
  couper le son.
- Lecteur : touches M (couper le son), flèches haut et bas (volume), Maj+flèches (5 secondes), E (exporter),
  Ctrl+C (copier), Suppr (Corbeille), Page préc. et Page suiv. (clip précédent ou suivant de la galerie).
- Lecteur : une piste qu'on n'entend pas mais qui part dans l'export le dit sous son nom. C'est le cas du
  Mix complet, coupé à la lecture par défaut.
- Réglages → Général : "Son à l'ouverture d'un clip" remplace "Couper le Mix complet à la lecture", avec un
  troisième choix, le Mix complet seul. Le choix fait avant est gardé. Adapté du code de JosueMeserom (#160).
- Lecteur : les pistes se replient pour laisser la place à la vidéo. Le choix est retenu d'un clip à
  l'autre.

### Modifié
- Installeur : en anglais quand Windows n'est ni en français, ni en anglais, ni en espagnol. Il était en français (#173, #184).
- Journaux et rapport de diagnostic en anglais (#173). Le détail technique d'une erreur affichée dans l'app est
  donc en anglais aussi, dans les trois langues.
- Un échec (replay désarmé, clip non sauvegardé, enregistrement arrêté...) a son propre son et sa
  notification, même quand le son et la notification de confirmation sont coupés. Un enregistrement
  interrompu qui ne peut pas être récupéré au démarrage est signalé de la même façon.
- Quitter pendant un enregistrement, un clip en cours, un export ou une compression demande d'abord
  confirmation.
- Un enregistrement terminé s'annonce "Enregistrement sauvegardé" au lieu de "Clip sauvegardé".
- Lecteur : la barre de lecture et les ondes des pistes sont à la même échelle, un même instant est au même
  endroit sur les deux.
- Lecteur : la vidéo prend la place dont les pistes n'ont pas besoin, et la barre qui les sépare se voit.
  "Ouvrir l'emplacement" et les raccourcis sont dans le menu "Plus d'actions".
- Lecteur : déplacer la fin de la découpe montre son image, comme pour le début. Les deux se calent sur une
  image, et les temps s'affichent au centième de seconde.
- Lecteur : les avertissements sur le clip tiennent en un seul message au lieu d'un par ligne, et les pistes
  restent visibles.
- Lecteur : le bouton des favoris dit ce qu'il fait, et les boutons M et S ont une infobulle.
- Lecteur : annuler un export ou une compression affiche "Export annulé" ou "Compression annulée".
- Lecteur : un clip qui ne se lit pas dit pourquoi une seule fois, et le bouton Lecture est grisé.
- Lecteur : Espace, virgule, point, I et O n'agissent plus sur le clip pendant qu'on règle un volume ou une
  poignée au clavier.
- Export : le mode, les pistes et le nom du fichier sont réunis sous le bouton "Options". Leur résumé reste
  affiché à côté quand la fenêtre est assez large.

### Corrigé
- Tampon sur le disque : changer un réglage pendant la sauvegarde d'un clip pouvait effacer les images que
  la sauvegarde n'avait pas encore lues.
- Raccourcis : Maj+F12 est refusé avec la vraie raison, comme F12 seule. Windows garde ces touches pour les
  débogueurs, et l'app annonçait qu'une autre application les avait prises.
- "Copier" réessaie pendant une demi-seconde quand une autre application occupe le presse-papiers, et dit
  que rien n'a été copié si cela ne suffit pas.
- Un enregistrement qui doit d'abord sauvegarder le replay dans un fichier à part prévient quand cette
  sauvegarde échoue.
- Raccourcis : quand plusieurs sont pris par une autre application, l'alerte les nomme tous.
- Le quota pouvait se désactiver sans alerte quand un clip arrivait dans le dossier au moment où il
  était changé.
- Quitter juste après avoir sauvegardé un replay ou arrêté un enregistrement ne laisse plus une vidéo
  illisible.
- Un encodeur vidéo qui s'arrête n'est plus annoncé comme une source de capture perdue.

## [2.0.0] - 2026-12-24

### Performances

| | 1.5 | 2.0 |
|---|---|---|
| Mémoire, page État | 130 Mo | 23 Mo |
| Mémoire, galerie de 500 clips, fenêtre en arrière-plan | 133 Mo | 31 Mo |
| Mémoire, lecture d'un clip à 3 pistes audio | 384 Mo | 120 Mo |
| Processeur, lecture d'un clip à 3 pistes audio | 3,0 % | 0,5 % |
| Cache audio du lecteur sur le disque | jusqu'à 2 Go | aucun |
| Taille de l'installeur (1.5.4 et 2.0.0) | 55 Mo | 59 Mo |

Mémoire et processeur : mesurés sur le même PC portable (i7-13650HX, Intel UHD et RTX 4060), replay
désarmé, avec la 1.5.1 et des versions de développement de la 2.0. La mémoire de la 1.5 compte ses
processus WebView2 et c'est une médiane ; celle de la 2.0 est la valeur la plus haute. Le processeur est
en part de la machine entière. Les clips lus ne sont pas les mêmes : un clip d'essai en 1440p à
60 images par seconde pour la 1.5, un replay d'une minute pour la 2.0.

### Ajouté
- Galerie : plusieurs clips se sélectionnent pour les compresser ou les envoyer à la Corbeille
  ensemble, avec une seule annulation. Adapté du code de JosueMeserom (#160).
- Lecteur : une barre entre la vidéo et les pistes audio se glisse pour agrandir l'une ou l'autre, à la
  souris ou avec les flèches. La hauteur choisie reste d'un clip à l'autre (#144). JosueMeserom avait
  aussi proposé du code pour cette barre (#161).
- Lecteur : à la fin de la découpe, la lecture peut continuer, s'arrêter ou reprendre en boucle.
  Adapté du code de JosueMeserom (#160).
- Réglages → Général : "Lire un clip en un clic", désactivé par défaut, ouvre et lance un clip d'un seul
  clic dans la galerie et dans "Derniers clips". Adapté du code de JosueMeserom (#160).
- Réglages → Replay & qualité : le débit de chaque préréglage s'affiche en Mb/s, à la
  résolution et aux images par seconde choisies (ENC-02). Adapté du code de JosueMeserom (#160).
- Réglages → Replay & qualité → Commun : débit audio des pistes, le même pour toutes, de 64 à
  320 kb/s, 192 par défaut (STO-01). Adapté du code de JosueMeserom (#160).
- Page Audio : la piste Jeu peut suivre une application choisie au lieu du jeu au premier
  plan (AUD-06).
- Page Audio : une application ajoutée dont le nom est déjà pris devient "Nom (2)".
- Page Capture : un écran choisi puis débranché garde sa carte, qui dit qu'il est absent.
- Premier lancement guidé (APP-06). Les vérifications ne s'affichent qu'en cas de problème,
  puis viennent une question par écran, un récapitulatif modifiable et un clip de test. Chaque réponse
  est enregistrée tout de suite. Le récapitulatif signale un raccourci déjà pris, un micro ou un écran
  débranché et un dossier où PalaClips ne peut pas écrire.
- Raccourcis : F1 à F11 s'utilisent aussi seules, sans Ctrl, Alt ni Maj. Réglages → Raccourcis
  avertit que la touche n'arrive alors plus au jeu (APP-05). Adapté du code de JosueMeserom (#160).
- Logo : triangle plus grand et liseré, lisible aussi à 16 pixels. Quand la barre des tâches est
  claire, l'icône de la zone de notification et celle de la fenêtre passent en version claire.
  Adapté de la proposition de JosueMeserom (#161).
- Interface et installeur en espagnol. Réglages → Général → Langue propose "Español", et un Windows
  en espagnol le choisit tout seul. Les notes de version y restent en anglais. Textes repris en grande
  partie du travail de JosueMeserom (#160, #161).
- Mise à jour : la progression du téléchargement s'affiche.

### Modifié
- L'interface est réécrite en natif : PalaClips n'utilise plus WebView2. La mise à jour
  depuis une version 1.5 garde les réglages, les clips, les raccourcis du menu Démarrer et du bureau, et
  le démarrage avec Windows.
- Lecteur : les formes d'onde sont lues directement dans le clip. PalaClips n'extrait plus les pistes
  audio dans son cache, qui pouvait prendre jusqu'à 2 Go.
- Premier lancement après la mise à jour : les données de l'ancienne interface et ce cache de pistes
  audio sont supprimés. Rien d'autre ne l'est.
- L'installeur n'a plus besoin du runtime Visual C++ sur le PC.

### Corrigé
- Raccourcis : quand la combinaison choisie est refusée, les raccourcis en place marchent de nouveau
  tout de suite. Avant, ils restaient coupés jusqu'à la sortie des réglages.
- Raccourcis : l'alerte "déjà pris par une autre application" disparaît dès que le raccourci est
  remplacé, ou libéré par l'autre application puis repris par PalaClips. Avant, elle restait affichée
  jusqu'à ce qu'on la ferme.
- Réglages → Raccourcis : un raccourci se change même quand un autre est pris par une autre
  application.
- Galerie : quand le dossier des clips disparaît (disque débranché), une alerte le dit en quelques
  secondes, et les clips reviennent dès qu'il est de nouveau là, sans relancer PalaClips. Ouvrir le
  dossier ne le recrée plus vide.
- Galerie : un index illisible est annoncé comme tel au lieu de "se charge encore", et un clip
  auquel Windows refuse l'accès n'est plus annoncé comme supprimé.
- Galerie : quand le dossier des clips change ou se recharge, l'arrêt de la surveillance en place ne peut
  plus bloquer une autre lecture de dossier de PalaClips. Vu seulement dans les tests, sous forte charge.
- Quota : une alerte prévient quand Windows refuse de supprimer des clips, par exemple ouverts dans
  une autre app.
- Export d'un extrait : le son enregistré juste avant la première image est gardé, au lieu de laisser
  un court silence au début.
- Export d'un extrait : un export sans aucune image échoue au lieu de laisser un fichier vide. Si le
  clip s'arrête avant la fin de la découpe, ou si le son d'une piste mixée arrive trop tard dans le
  fichier et manque, un message le dit à côté du fichier exporté. L'export précis garde les dernières
  images du clip.
- Compresser : si le son d'une piste mixée arrive trop tard dans le clip pour être gardé, la ligne du
  fichier terminé le dit, avec les pistes concernées. Avant, rien ne le signalait.
- Export d'un extrait : deux exports lancés avec le même nom écrivent deux fichiers (`_2`). Avant, le
  second remplaçait le premier.
- Compression : quand un fichier d'un lot est refusé, le message donne son nom.
- Un journal des enregistrements illisible est signalé au démarrage au lieu de passer pour vide, et un
  enregistrement interrompu impossible à récupérer est nommé, avec la cause (s'il y en a plusieurs,
  tous sont nommés et les causes sont dans le journal). S'il est sur un disque débranché, PalaClips
  réessaie au démarrage suivant au lieu de l'oublier.
- Galerie : quand la bibliothèque ne peut pas être mise à jour après un changement du dossier des
  clips, une alerte le dit et elle se recharge seule.
- Échecs qui n'allaient que dans le journal, maintenant affichés : raccourcis enregistrés devenus non
  valables, action demandée par un raccourci ou par le menu de la zone de notification, clip
  enregistré que la galerie ne peut pas lister, quota impossible à appliquer, journal impossible à
  écrire. Au premier lancement, un dossier des clips non inscriptible donne la cause, sans le numéro
  d'erreur de Windows.
- Enregistrement terminé alors que le journal des enregistrements est bloqué : la vidéo est annoncée
  comme sauvegardée au lieu de passer pour un échec.
- Compression : si les encodeurs ne peuvent pas être lus, le fichier échoue avec la cause au lieu de
  passer par le processeur.
- Notification d'un clip : la durée s'affiche en heures à partir d'une heure (1:15:00 au lieu de
  75:00), et toujours avec deux chiffres pour les minutes (01:15 au lieu de 1:15).
- Compression de plusieurs fichiers : si l'un d'eux est illisible, aucun n'entre dans la file. Avant,
  ceux placés avant lui y restaient sans démarrer, et un nouvel essai les ajoutait une deuxième fois.
- Dossier des clips inaccessible au lancement : un message dit quoi faire.
- Bibliothèque des clips qui ne se charge pas : une alerte donne la cause, et PalaClips réessaie
  toutes les 5 secondes. Avant, rien ne s'affichait.
- Réglages illisibles au lancement parce qu'un autre programme tient le fichier : PalaClips n'écrit
  plus par-dessus et demande de relancer.
- Raccourcis : si les nouveaux ne peuvent pas être enregistrés dans les réglages, les précédents
  reviennent tout de suite. Si ceux du fichier de réglages sont invalides, quitter la page des
  raccourcis remet ceux par défaut au lieu de n'en laisser aucun.
- Lecteur : mettre en solo le mix complet coupé par le réglage le fait entendre. Avant, le lecteur
  restait muet.
- Réglages : un changement qui attend "Appliquer" n'est plus enregistré tout seul quand le replay
  redémarre pour en prendre un autre ou après une coupure de la capture.
- Capture coupée puis relancée : l'alerte et une notification disent que les secondes en mémoire sont
  perdues. Si un clip demandé juste après est trop court, le message ne parle plus du dernier clip.
- Réglages > Capture : les aperçus en direct prennent moins de mémoire. Sur une puce graphique intégrée,
  l'aperçu d'un écran en 2560 x 1600 passe de 68 à 23 Mo.
- Réglages de capture et de vidéo : la mémoire prise pour essayer l'encodeur après un changement est rendue
  tout de suite, au lieu de rester occupée 7 s.
- Audio : "Parcourir" met entre guillemets le nom d'une appli qui a déjà sa piste.
- Capture qui retombe moins de 10 s après chaque relance : après trois essais, le replay s'arrête et une
  alerte le dit. Avant, PalaClips la relançait sans fin.
- Page État : après un calibrage fait replay arrêté, elle n'affiche plus l'écran principal comme s'il
  était capturé.
- Enregistrement repris après une coupure : si le nouveau fichier est refusé, un replay qui n'était pas
  armé ne le devient plus.
- Page État : le mix complet n'affiche plus un nom interne en français ("tout sauf PalaClips").
- Export et compression d'une partie de vidéo : sur certaines vidéos venues d'une autre app (images
  réordonnées), le début pouvait manquer, jusqu'à une image clé entière. La partie commence
  maintenant au bon endroit.
- Export et compression d'une partie de vidéo : quand la première image lisible arrive plus d'une
  demi-seconde après le début choisi, le résultat le dit au lieu de commencer plus tard sans rien
  signaler.
- Export : un export interrompu par une erreur interne ne laisse plus de fichier partiel, qui
  bloquait son nom pour les exports suivants.
- Export et compression avec plusieurs pistes mélangées : une piste plus courte que les autres
  n'oblige plus à garder tout le son en mémoire, et l'arrondi des dates ne laisse plus de petits trous
  dans le son.
- Compression d'un fichier .ts : la fin de la vidéo n'est plus coupée, et le début n'attend plus une
  seconde ou deux sans image.
- Compression d'une partie de vidéo : quand le clip s'arrête plus d'une demi-seconde avant la fin
  choisie, le résultat le dit.
- Compression d'un fichier .ts ou .avi déjà sous la taille choisie : il est copié tel quel, sans perte
  de qualité. Avant, la copie échouait et la vidéo était réencodée.
- Compression d'un fichier .mkv : le son qui précède la première image n'est plus perdu.
- PalaClips quitté pendant un export ou une compression : le fichier commencé (`.part.mp4`) ne reste
  plus dans le dossier des clips.
- Page État : pendant un export ou une compression, le fichier en cours d'écriture ne prend plus la place
  d'un clip dans "Derniers clips", et le journal n'y ajoute plus une erreur toutes les deux secondes.
- Capture coupée puis relancée : l'alerte disparaît dès que la capture est revenue, même si le nouveau
  fichier d'un enregistrement est refusé. Avant, elle continuait d'annoncer une relance en cours.
- Arrêter un enregistrement pendant que PalaClips relance la capture l'arrête vraiment. Avant, la
  demande était prise pour un démarrage et l'enregistrement continuait.
- Capture qui retombe : arrêter puis réarmer le replay, ou changer de source, redonne les trois essais
  de relance.
- Le replay démarre et repart environ 0,4 s plus vite (mesuré avec une RTX 4070 Super) : seul
  l'encodeur choisi est essayé.
- Journal : une sortie audio, un périphérique ou un écran que Windows ne sait pas lire est noté une
  fois, un événement perdu est noté, et l'aperçu n'y écrit plus un avertissement par seconde.
- Réglages : un changement refusé par le moteur revient à l'ancienne valeur, aussi dans le fichier de
  réglages. Avant, il restait enregistré et revenait au lancement suivant.
- Quota : quand d'anciens clips arrivent dans le dossier après l'accord, ou redeviennent lisibles, il est
  désactivé avec une alerte au lieu de les supprimer. Un quota réglé avant cette version suit la même
  règle : au premier lancement, il continue s'il n'a rien à supprimer.
- Quota : il ne supprime plus rien pendant qu'une vidéo est copiée dans le dossier, sa taille et sa date
  n'étant pas encore connues. Il s'applique à la fin de la copie.
- Quota : quand un sous-dossier ou une vidéo est impossible à lire, le message nomme son chemin.
- Quota : le changer pendant que PalaClips compte les clips ne vaut plus accord pour la nouvelle valeur.
- Compression : deux parties d'une même vidéo à la même taille, ou deux vidéos de même nom, écrivent deux
  fichiers. Avant, la seconde remplaçait la première. Un nouvel essai ne remplace plus rien non plus.
- Compression d'une partie de vidéo sans aucune image : elle échoue et le dit, au lieu de laisser un
  fichier sans image.
- Réinitialiser les réglages : un raccourci par défaut déjà pris par une autre app n'empêche plus de
  remettre le reste à zéro.
- Compression : une erreur interne sur un fichier le marque en échec et passe au suivant. Avant, la
  file restait bloquée jusqu'à la relance de PalaClips.
- Mise à jour : quand l'installeur ne se lance pas ou échoue, PalaClips le dit et se rouvre. Avant, l'app
  restait ouverte sans pouvoir enregistrer, ou fermée. L'installeur ne se termine plus normalement quand un
  fichier n'a pas pu être remplacé.
- Mise à jour : une erreur du serveur n'est plus annoncée comme une coupure d'Internet, un installeur
  bloqué, par exemple par un antivirus, comme un manque de place, ni "à jour" après une recherche ratée.
- Désinstallation : quand le programme ne peut pas être supprimé, elle s'arrête, le dit et peut être
  relancée. Avant, elle se disait réussie et retirait son entrée de la liste des applications.
- Installeur : fautes corrigées dans les textes en français.
- Démarrage avec Windows activé depuis une version 1.x lancée en administrateur : la mise à jour le garde.
  L'interrupteur ne s'affiche plus activé quand le programme inscrit n'existe plus.
- Lecteur : une piste absente du fichier est signalée au lieu de rester en préparation, et un son en PCM ou
  en FLAC a sa forme d'onde.
- Réglages → Stockage : un dossier des clips où PalaClips ne peut rien écrire est refusé avec la cause.
  Avant, il était accepté et l'échec n'apparaissait qu'à la première sauvegarde.
- Raccourci de sauvegarde : l'assistant, la page État et la galerie vide l'annoncent de la même façon, et
  seulement s'il marche.
- Diagnostic : un journal ou des réglages illisibles sont nommés dans le rapport, avec la cause. Avant,
  ils manquaient dans le fichier sans que rien ne le dise.

## [1.5.4] - 2026-12-23

### Corrigé
- Mise en veille du PC avec le replay armé : au réveil, PalaClips ne prend plus des gigaoctets de mémoire
  (#171). Avant, il fabriquait le son et les images de toute la durée de la veille, et gardait cette
  mémoire jusqu'à sa fermeture. Le replay repart maintenant de zéro au réveil, et un enregistrement en
  cours continue dans un nouveau fichier. Si la veille a coupé des secondes encore utiles, une alerte le dit.
  Si l'écran ne revient pas après le réveil, le replay s'arrête et une alerte le dit.
- Enregistrement en cours quand la capture ne peut pas repartir après une panne : l'alerte dit qu'il est
  arrêté, et pourquoi. Avant, elle continuait d'annoncer un nouveau fichier.
- Clip en cours coupé par une panne de la capture ou par la veille : une alerte dit qu'il s'arrête avant la
  fin et que son début est gardé. Avant, il finissait plus tôt sans le dire.
- Enregistrement en cours qui ne repart pas après une panne alors que le replay repart : une alerte dit que
  les secondes en mémoire sont perdues, sans annoncer un nouveau fichier.
- Replay arrêté ou impossible à armer, enregistrement arrêté ou clip coupé : une notification Windows le dit
  aussi, si les notifications de PalaClips sont actives. Ce qui s'arrête au même moment tient dans une seule
  notification. Si la capture ne revient pas après plusieurs essais, l'arrêt est annoncé après le clip coupé.
- Alerte fermée : elle revient si le même problème se reproduit. Avant, elle restait masquée.
- Calibrage du son dont la capture se coupe : il échoue et dit pourquoi. Si le replay était désarmé,
  PalaClips ne l'affiche plus armé alors que rien n'est capturé ; s'il était armé, PalaClips essaie jusqu'à
  trois fois de le réarmer.
- Quota de stockage : choisir un dossier des clips qui contient déjà plus que le quota, ou dans lequel une
  vidéo est encore en cours de copie, ne supprime plus de clips sans demander. PalaClips désactive le quota
  et le dit ; il se réactive dans Réglages, Stockage, qui montre le nombre de clips à supprimer et leur taille
  totale. Une confirmation restée ouverte ne s'applique plus au dossier choisi ensuite, ni à des clips qu'elle
  n'a pas comptés.
- Quota de stockage : la valeur reste modifiable pendant la confirmation. Avant, une réactivation ne
  proposait que 100 Go. Si l'enregistrement du réglage échoue, l'interrupteur revient à la valeur en place.
- Quota de stockage : avec un dossier des clips introuvable (disque débranché) ou impossible à lire en
  entier, PalaClips le dit au lieu d'accepter un quota sans montrer ce qu'il supprimerait. Si c'est une vidéo
  encore en cours de copie ou verrouillée, il donne son nom.

## [1.5.3] - 2026-12-22

### Corrigé
- Dossier des clips inaccessible au lancement (disque débranché, dossier déplacé) : les favoris et
  les mixages ne sont plus perdus. Les clips les retrouvent quand le dossier revient au même endroit,
  au plus tard au lancement suivant.
- Clip introuvable puis revenu à la même place : il retrouve son favori et son mixage.

## [1.5.2] - 2026-12-18

### Corrigé
- Replay en mémoire avec l'encodeur Intel Quick Sync : chaque image gardait un tampon de plusieurs
  Mo, presque vide. Pour 30 s de replay en 2560 x 1600 à 60 i/s (164 Mo de vidéo), la mémoire engagée
  par le moteur passe d'environ 11 Go à moins de 500 Mo. La mémoire réellement occupée, celle du
  Gestionnaire des tâches, baisse peu.

## [1.5.1] - 2026-12-18

### Sécurité
- Mise à jour des composants touchés par des failles publiées : SQLite (index des clips), `zip`
  (module de mise à jour), `serde_json`, `url` et `cookie`. Côté développement, Vite passe en
  8.3.8 ; son serveur de développement n'est pas livré avec l'app.

## [1.5.0] - 2026-12-17

### Ajouté
- Réglages → Jeux : classe une appli en "Jeu" (reconnue même en fenêtre, une appli non
  classée ne la remplace plus tant qu'elle tourne) ou "Ignorée" (jamais prise pour un jeu). Le
  classement vaut pour la piste Jeu, le nom et le dossier des clips (AUD-06, #149). Certaines
  applis du Microsoft Store ne sont pas reconnues, même classées en "Jeu".

### Corrigé
- Une fenêtre de surcouche qui couvre l'écran n'est plus prise pour le jeu (AUD-06, #149).
- Pendant un enregistrement, le bandeau des réglages, le dialogue de sortie et le résultat du
  calibrage disent que le changement attend la fin de l'enregistrement ; ils annonçaient un
  redémarrage immédiat du replay.

## [1.4.3] - 2026-12-16

### Corrigé
- Clips sans jeu détecté : le dossier et le nom du fichier suivent la langue de l'app ("Desktop" en
  anglais, "Bureau" en français) au lieu de toujours valoir "Bureau". Les clips déjà enregistrés
  gardent leur dossier et leur nom (STO-02, STO-03, #146).
- "Réinitialiser les réglages" remet aussi les noms par défaut (pistes, clips sans jeu) dans la
  langue de Windows, sans attendre un autre réglage ou un redémarrage.

## [1.4.2] - 2026-11-29

### Corrigé
- Compression : le clip compressé suit les pistes coupées, isolées ou réglées dans le lecteur.
  Avec la piste unique, les pistes entendues sont mixées avec leur volume, au lieu de garder le
  Mix complet qui contenait encore les pistes coupées ; avec "Garder toutes les pistes", seules
  les pistes non coupées restent. Un clip dont on n'a touché aucune piste garde la piste 1 seule
  (CMP-04, GAL-04).
- Les boutons qui ouvrent le dossier d'un clip (galerie, lecteur, fin d'export, fin de
  compression) ouvraient Documents quand le chemin du clip contenait une espace ; le clip est
  maintenant sélectionné dans son dossier.

## [1.4.1] - 2026-10-28

### Corrigé
- État : on peut ouvrir un clip depuis "Derniers clips". Double-clic ou Entrée sur une carte
  (cartes focusables, focus visible, nom lu par un lecteur d'écran) ouvre le clip dans le lecteur
  de la Galerie ; le fermer ramène à État. Si le fichier a disparu entre-temps, un message
  s'affiche sur État et la carte est retirée (GAL-03).

## [1.4.0] - 2026-10-28

### Ajouté
- Lecteur : réglage "Couper le Mix complet à la lecture" (Général, activé par défaut). À
  l'ouverture d'un clip qui a une piste Jeu ou une piste d'appli, la piste 1 est coupée pour ne
  rien entendre en double ; elle se réactive avec M. L'état muet/solo/volume est retenu par
  clip. L'export et la compression gardent la piste 1 tant qu'on ne l'a pas coupée soi-même
  (GAL-04).
- Son "clip terminé" à la fin d'un clip avec "après" (La → Mi → La à l'octave), distinct du
  carillon de l'appui et des sons d'enregistrement, soumis à "Son de confirmation" et exclu des
  clips en "Tous les sons sauf PalaClips" (RPL-10). La fin d'un enregistrement ne joue plus le
  carillon de sauvegarde par-dessus son propre son.
- Réglages → Replay & qualité en trois onglets (Replay, Enregistrement, Commun), chacun avec son
  estimation de taille ; l'onglet est retenu pendant la session, un point marque l'onglet qui a
  un changement non appliqué, et le résumé de l'enregistrement sur État ouvre l'onglet
  Enregistrement (APP-15).

### Modifié
- État : en fenêtre large, "Derniers clips" et la colonne des pistes et performances défilent
  chacun de leur côté sous le bandeau ; sous 1000 px, la page défile comme avant. 12 derniers
  clips au lieu de 5.
- État : la cellule Source affiche la vraie source ("2560×1440 · 240 Hz" pour un écran, la
  taille de la fenêtre capturée pour une fenêtre), mise à jour en direct ; la qualité enregistrée
  reste dans le résumé de la cellule Replay.
- Lecteur : pendant le glisser sur la barre de temps ou une piste, le curseur, le temps et la
  zone jouée suivent la souris à chaque image ; l'image est chargée quand la souris s'arrête
  (120 ms) et au relâchement, une demande à la fois. Sur un clip 1440p120 HEVC de 3 min :
  2 chargements au lieu de 122, curseur redessiné toutes les 17 ms au lieu d'être figé (GAL-03).

## [1.3.1] - 2026-10-26

### Ajouté
- Lecteur : un clic ou un glisser sur n'importe quelle piste audio déplace la tête de lecture ;
  elle se cale sur l'entrée et la sortie quand elle passe tout près, et suit l'entrée quand on
  la déplace (GAL-03).

### Corrigé
- Les sons de PalaClips (carillon de sauvegarde, début et fin d'enregistrement) n'entrent plus
  dans la piste 1 en mode "Audio du bureau" : sa source est "Tous les sons sauf PalaClips"
  par défaut, ou une sortie précise au choix. Une config qui avait déjà ce mode garde
  sa sortie et son calibrage.
- Un clip supprimé ou renommé (galerie, Explorateur, quota), un fichier ajouté ou un changement
  de dossier met à jour tout de suite "Derniers clips" et l'espace disque sur État, sans
  relancer ni changer de page. Ouvrir un clip dont le fichier a disparu affiche "Ce fichier
  n'existe plus" et retire la carte ; le lecteur se ferme si son clip est supprimé ; le choix
  des clips à compresser et les brouillons de compression suivent aussi.

## [1.3.0] - 2026-10-26

### Ajouté
- Qualité propre de l'enregistrement (REC-07) : dans Réglages → Replay & qualité,
  l'enregistrement suit le replay ou prend son codec, sa qualité, ses images par seconde et sa
  résolution. Le replay continue pendant l'enregistrement et reste sauvegardable.
- Estimation de la taille des clips (RPL-11) : Mo par minute, taille d'un clip, avec l'"après",
  et Mo par minute et par heure pour l'enregistrement.
- Accès direct à Replay & qualité : résumé de la qualité cliquable sur État, bouton sur Capture.
- Son au début et à la fin d'un enregistrement (désactivable avec le son de confirmation).

### Modifié
- Plus de maximum de pistes d'applis : au-delà de 12, une note dit ce qu'elles coûtent.
- Moins de processeur avec beaucoup de pistes d'applis (un seul relevé des processus pour
  toutes les pistes : 11,5 % → 7 % de la machine à 24 pistes).

### Corrigé
- Compression "Garder toutes les pistes" avec beaucoup de pistes : le débit audio baisse au
  lieu de refuser une cible pourtant suffisante.
- Des réglages ne semblaient pris en compte qu'après une relance : l'écran État
  affichait encore l'ancienne durée du replay et l'ancien raccourci, et une page ouverte avant
  un changement fait ailleurs pouvait l'écraser. Le moteur appliquait déjà chaque réglage ; la
  config affichée suit maintenant chaque changement, et chaque page n'envoie que ce qu'elle
  modifie.

## [1.2.0] - 2026-10-24

### Ajouté
- Enregistrer après la sauvegarde (RPL-10) : réglage "Après l'appui" (0 s par défaut,
  jusqu'à 10 min) dans Réglages → Replay & qualité. Le tampon est écrit tout de suite dans un MP4
  hybride, puis le direct y est ajouté jusqu'à la fin ; un nouvel appui prolonge le même clip ;
  "Terminer maintenant" sur État et dans la zone de notification ; carillon et notification
  "Clip en cours" à l'appui. Clip récupéré au démarrage après un arrêt brutal.
- Compression à une taille cible (CMP-01 à 05) : page Compression (20 Mo Discord,
  50 Mo Nitro Basic, 500 Mo Nitro ou taille libre ; H.264 ou AV1 ; piste 1 seule ou toutes les
  pistes), résolution et images par seconde choisies selon la taille, taille vérifiée et
  nouvel essai si besoin, jamais au-dessus de la cible ; HDR converti en SDR ; original déjà
  sous la cible copié sans réencodage. Depuis la galerie (un ou plusieurs clips), le lecteur
  (découpe comprise) ou par glisser-déposer depuis l'Explorateur ; file d'attente qui continue
  fenêtre fermée ; Copier, Ouvrir le dossier, Réessayer.
- CLI : `replay --after`, `compress` ; bancs `post-roll.ps1`, `post-roll-memory.ps1`,
  `compress-check.ps1`, `clip-continuity.py`.

### Changé
- Barre latérale : État, Galerie, Capture, Audio, Compression, Réglages ; Capture et Audio
  sortent de Réglages (APP-14). Quitter une page, une section de Réglages ou fermer la
  fenêtre avec un changement non appliqué demande "Appliquer et redémarrer", "Ne pas
  appliquer" ou "Rester". Liens directs depuis État et les alertes.
- Tailles affichées en unités binaires, comme l'Explorateur et Discord.

## [1.1.1] - 2026-10-22

### Corrigé
- Encodage H.264 sur le processeur : environ 170 Mo de mémoire en 1080p au lieu de ~720 Mo, et
  moins de CPU, en limitant les fils de l'encodeur de Windows (2 jusqu'à 1080p60, 4 au-delà).
- Windows en édition N ou KN sans Media Feature Pack : l'encodage sur le processeur passe tout
  seul en AV1 au lieu d'échouer en H.264 ; Réglages le dit sous Codec.

### Ajouté
- CLI : `probe-mf` (pilote l'encodeur H.264 de Windows et mesure sa mémoire selon ses réglages).

## [1.1.0] - 2026-10-22

### Ajouté
- Encodage par le processeur quand aucun encodeur de la carte graphique ne marche : H.264 par
  l'encodeur logiciel de Windows, AV1 par SVT-AV1, détectés par un encodage de test réel
  (ENC-06). Conversion d'image sur le GPU puis une seule relecture, ou par le
  processeur quand il n'y a pas de Video Processor (machine virtuelle) ; fils d'encodage en
  priorité basse ; au-delà d'une demi-seconde de retard, des images sont sautées et l'alerte
  "le processeur n'arrive pas à encoder" s'affiche.
- Réglage "Encodeur" dans Réglages → Replay & qualité : Automatique (carte graphique si elle
  marche, sinon processeur), Carte graphique ou Processeur. Sur le processeur : passage en
  1080p30, avertissement sur la charge en jeu, mémoire de l'encodeur ajoutée à l'estimation.
- Découpe précise et export réencodent aussi sur le processeur sans encodeur matériel du codec.
- CLI : `--encoder auto|materiel|cpu`, `probe-encoder-threads` ; banc `scripts/cpu-encoders.ps1`
  (coût et qualité des encodeurs logiciels), `fps-impact.ps1 -Cpu`, `t2-av-sync.ps1 -VideoArgs`.

### Changé
- Premier lancement : sans encodeur matériel, il propose le processeur au lieu de bloquer ;
  il ne bloque plus que si aucun encodeur ne marche.
- Panneau de performances : "Processeur · H.264" au lieu du nom de l'encodeur FFmpeg.
- Message "aucun encodeur de la carte graphique" : propose de choisir le processeur.
- Notes de version : un court résumé rédigé en français et en anglais remplace la liste brute
  des PR, sur GitHub comme dans l'app ; l'app n'affiche que la partie dans sa langue.
- Essai de mise à jour (`scripts/update-test.ps1`) : version prise dans le tag de test, notes
  de version réelles dans le flux local.

## [1.0.0] - 2026-10-21

### Ajouté
- Création du repo : workspace Cargo (`palaclips-engine`, `palaclips-cli`, app Tauri 2),
  front React 19 + TypeScript + Tailwind 4, CI Windows.
- Moteur : horloge `Hns` (QPC), `EngineConfig` validée, contrat `EngineEvent`, file de replay
  `PacketRing` purgée par âge, estimation de RAM, avec tests.
- CLI `palaclips-cli ffmpeg-info` : version de FFmpeg et encodeurs vidéo matériels
  disponibles (NVENC, AMF, QSV, Media Foundation).
- Liaison FFmpeg 8.1 LGPL via `rsmpeg` 0.18 ; `cargo run`/`cargo test` trouvent les DLL seuls.
- `check-env.ps1` détecte les problèmes clang/Visual Studio.
- Contexte produit `PRODUCT.md` et direction visuelle "Écran d'après-match".
- Capture vidéo (phase 1) : écrans et fenêtres par Windows Graphics Capture, fenêtre retrouvée
  par nom d'exe, conversion NV12 et mise à l'échelle sur le GPU, encodage matériel H.264 /
  HEVC / AV1 sans copie CPU, fps constant sur l'horloge QPC, curseur et bordure réglables,
  changement de résolution à chaud, repli fenêtre → écran.
- Encodeurs détectés par un encodage de test réel (NVENC, AMF, Quick Sync) avec la raison d'un
  échec ; message clair si aucun ; logs FFmpeg dans les journaux au lieu de la console.
- Préréglages de débit Qualité / Équilibré / Léger et débit libre.
- Écran HDR : la vidéo garde les couleurs de l'écran au lieu d'être délavée.
- CLI : `list-targets`, `resolve-target`, `probe-wgc`, `probe-hdr`, `capture-video`.
- Documentation : SPEC V1, architecture, ADR, protocoles de test.
- Audio (phase 2) : piste "Mix complet" (tout ce qui sort par défaut) et piste "Micro"
  (gain réglable) en AAC dans le MP4, synchronisées sur la même horloge que la vidéo ; les
  silences et les coupures sont comblés sans décaler la synchro ; la capture suit le
  périphérique par défaut quand on change de sortie ou qu'on débranche le casque.
- Décalage de synchro par piste, pour compenser les périphériques virtuels comme Voicemeeter.
- CLI : `capture-av`, `probe-audio`, `probe-av-emitter` ; script de test de synchro sur une
  heure (`scripts/t2-av-sync.ps1`).

- Une piste par logiciel (capture de l'appli et de ses processus enfants), retrouvée par nom
  d'exe et rattachée seule quand l'appli est fermée puis relancée ; piste "Jeu" ; alerte si une piste d'appli reste muette alors que l'appli émet du
  son.
- CLI : `list-audio-sessions`, `capture-apps`, `probe-audio --app`, `play-tone`.
- Replay instantané (phase 4) : les dernières secondes (5 s à 60 min) gardées en RAM ou sur
  disque ; une sauvegarde écrit le clip en quelques millisecondes sans arrêter la capture, à
  partir d'une image clé, toutes les pistes alignées et de même durée, rangé dans
  `Vidéos\PalaClips\<Jeu>\` sous le nom `<Jeu>_<date>_<heure>_replay.mp4`.
- Changer de zone de capture ou de sources redémarre le tampon de replay proprement.
- CLI : `replay` (Entrée = sauvegarder, affiche la mémoire et la latence).
- Application (phase 5, socle) : icône dans la zone de notification (Ouvrir, Sauvegarder le
  replay, Quitter), une seule instance, fermer la fenêtre ne coupe pas le replay ; `Alt+F10`
  sauvegarde le replay depuis n'importe quel jeu, avec une alerte qui explique quoi faire si
  le raccourci est déjà pris (overlay NVIDIA).
- Chaque clip sauvegardé a sa miniature ; la liste des derniers clips donne leur durée et le
  nom de leurs pistes lu dans le fichier ; espace disque restant.
- Niveaux audio de chaque piste en direct quand la fenêtre est ouverte (moins souvent sans
  focus, rien quand elle est réduite ou fermée).
- Écran État : le replay (armé ou non, secondes en mémoire, RAM utilisée, Sauvegarder,
  Armer/Désarmer), la source capturée, l'espace disque, les alertes, chaque piste audio dans
  l'ordre du fichier avec sa couleur, son vumètre, sa crête et son état (en attente de l'appli,
  muette...), et les derniers clips avec miniature. Thèmes sombre et clair, polices embarquées.
- Menu de la zone de notification : armer et désarmer le replay.
- Écran Réglages : sections Raccourcis (saisie en appuyant sur la combinaison, conflits
  signalés) et Général (démarrage avec Windows, armement au démarrage, son et notification de
  confirmation, thème Système / Sombre / Clair, réinitialisation) ; les autres sections
  suivent.
- Raccourcis personnalisables (sauvegarder, armer/désarmer le replay) : refus des
  combinaisons de Windows et des touches qui gêneraient en jeu, retour aux raccourcis
  précédents si une autre appli a déjà pris la combinaison.
- Réglages > Replay & qualité : durée, tampon en RAM ou sur disque, codec (ceux que la carte
  graphique ne sait pas encoder sont grisés), qualité et débit libre, i/s et résolution de
  sortie avec valeur libre, intervalle d'images clés. Taille du tampon estimée en direct,
  alerte au-delà de 40 % de la RAM disponible avec passage sur disque en un clic ; un
  changement qui redémarre le replay armé demande confirmation.
- La résolution de sortie ne dépasse jamais celle de la source. Un changement vidéo est
  vérifié avant d'être appliqué (limite du codec, puis essai réel de l'encodeur) avec un
  message clair en cas de refus, par exemple 5120×1440 en H.264. "Réglages appliqués"
  s'affiche quand un changement en attente part au désarmement du replay.
- `PALACLIPS_CONFIG_DIR` : dossier de réglages séparé, pour les essais.
- Assistant de calibrage de la synchro (Réglages > Audio) : flash + bip sur l'écran principal
  pendant 10 s, mesure de chaque piste dans PalaClips même (sans Python ni FFmpeg externe),
  décalage proposé par piste à appliquer d'un clic. La référence est la capture par processus
  de l'émetteur : seul l'excédent de chaque piste est compensé (Jeu et applis 0 ms). Au
  casque, l'assistant demande de coller un écouteur contre le micro. CLI
  `palaclips-cli calibrate`.
- Réglages > Audio : pistes dans l'ordre du fichier avec vumètre, nom modifiable (Mix, Micro
  et Jeu compris), décalage de synchro par piste, sortie et micro au choix, gain du micro,
  piste Jeu automatique, nombre maximal de pistes d'applis ; ajout d'une appli parmi celles
  qui font du son (avec vumètre), les autres applis ouvertes ou un .exe à parcourir.
- CLI `palaclips-cli audio-sources` : périphériques et applis qui ont une session audio.
- Réglages > Capture : écrans et fenêtres en vignettes avec aperçu en direct (~1 image/s,
  seulement pendant que la section est visible), icône et nom de l'appli ; curseur et bordure
  jaune réglables ; changer de cible pendant que le replay tourne demande confirmation.
- CLI `palaclips-cli preview` : aperçus JPEG et icône d'une cible.
- Réglages > Stockage : dossier des clips choisi avec le sélecteur de Windows et ouvert dans
  l'Explorateur, espace libre affiché, noms des jeux modifiables. Un nom qui ne peut pas
  servir de nom de dossier (caractères interdits, noms réservés comme CON ou NUL) est refusé
  avec un message clair.
- CLI `palaclips-cli try-output` : essaie l'encodeur matériel à une taille et un fps donnés.
- Démarrage avec Windows (option) : PalaClips s'ouvre directement dans la zone de
  notification, sans fenêtre.
- Un nouveau clip commence où le précédent s'est arrêté : plus de minute répétée d'un clip à
  l'autre ; le temps en mémoire repart de zéro après chaque sauvegarde. Un double appui sur
  le raccourci ne crée plus de clip d'une seconde.
- Sauvegarde confirmée par un petit carillon joué par PalaClips, même en jeu quand Windows
  bloque les notifications, et par une notification ; les deux sont désactivables.
- Les clips sont rangés sous le vrai nom du jeu ("Fortnite" au lieu de
  "FortniteClient-Win64-Shipping"), lu dans l'exe ou tiré de son nom ; le nom est gardé une
  fois choisi.
- CLI : `game-name` (nom de jeu choisi pour un exe en cours).
- Les réglages sont enregistrés (`%APPDATA%\PalaClips\settings.json`) et retrouvés au
  démarrage ; un fichier abîmé est mis de côté et remplacé par les réglages par défaut, avec
  une alerte ; retour aux réglages par défaut possible.
- CLI : `probe-memory`, `recent-clips`, `replay --levels`, `replay --no-arm` ; scripts
  `engine-memory.ps1`, `nvenc-quality.ps1`.
- Enregistrement manuel (écran État, raccourci `Ctrl+Alt+F9`, zone de notification avec un
  point rouge pendant l'enregistrement) sur la même capture que le replay, sans coût en plus ;
  fichier lisible jusqu'à la dernière seconde même après un arrêt brutal ; option pour
  commencer par le replay en mémoire et découpage par durée ou par taille (Réglages >
  Enregistrement). Un enregistrement interrompu (plantage, coupure) est réparé au démarrage
  suivant et apparaît comme un clip normal.
- Bibliothèque des clips : index rapide du dossier des clips, mis à jour tout seul quand un clip
  est ajouté, renommé ou supprimé hors de l'app ; favoris ; renommer, mettre à la Corbeille,
  montrer dans l'Explorateur.
- Quota de disque (Réglages > Stockage) : au-delà, les plus anciens clips non favoris sont
  supprimés définitivement ; PalaClips dit combien et quelle taille avant d'appliquer.
- Disque plein : alerte sous 2 Go libres pendant un enregistrement, arrêt propre sous 300 Mo
  (le fichier reste lisible) ; une sauvegarde du replay qui ne tiendrait pas est refusée avec
  un message clair.
- Interface en français et en anglais (Réglages > Général > Langue), langue de Windows par
  défaut : écrans, alertes, erreurs, menu de la zone de notification et notifications. Les
  pistes non renommées (Mix, Micro, Jeu) prennent le nom de la langue choisie, à l'écran
  comme dans les clips ; renommer une piste ne redémarre plus le replay.
- Galerie : grille de clips fluide même avec 5 000 clips, filtres (jeu, type, favoris,
  période), tri, recherche, menu d'actions au clic droit et au clavier. Lecteur intégré avec
  pistes audio séparées (muet, solo, volume), déplacements rapides même sur un clip de 4 Go,
  mémoire stable sur un enregistrement d'une heure ; découpe rapide ou précise et export des
  pistes choisies ou mixées. Un clic sélectionne un clip (les raccourcis agissent dessus), un
  double-clic ou Entrée l'ouvre.
- La piste 1 (Mix complet) est la somme des pistes que tu enregistres : ton micro, le jeu et
  les applis choisies, comme la piste du stream sur OBS. Un clip collé dans Discord contient ta
  voix, sans les notifications ni la musique du bureau. Les autres pistes restent séparées pour
  le montage. Réglages > Audio : "Aussi dans Mix complet" (micro) et "Audio du bureau"
  (toute la sortie à la place des pistes Jeu et applis).
- Écran État : section "Performances" repliable, CPU de PalaClips en % de la machine, RAM
  hors tampon, tampon, encodeur, images répétées et en retard ; rien n'est mesuré quand elle
  est fermée.
- Installateur Windows par utilisateur : FFmpeg et ses licences (LGPL v3, GPL v3) inclus, page
  de licence ; à la désinstallation, une case dit ce qui part (réglages, historique et favoris
  de la galerie), jamais les clips.
- Réglages > Replay & qualité : "Quand le GPU est à fond": Priorité au jeu (défaut, le jeu
  garde ses fps) ou Priorité à la capture (vidéo fluide, environ 7 % de fps en moins).
- Alertes "GPU à fond" (limite les fps du jeu ou choisis la priorité à la capture) et "plein
  écran exclusif" (passe le jeu en plein écran fenêtré ou sans bordure).
- CLI : `probe-gpu-priority`, `probe-fullscreen` ; scénario `scripts/app-crash.ps1`.
- Journaux de l'app : un fichier par jour, 7 jours gardés, paniques comprises.
- Réglages > Général : "Exporter un diagnostic", un zip avec les journaux, les réglages et
  les infos système (Windows, processeur, carte graphique et pilote, écrans, encodeurs,
  périphériques audio, fuseau horaire), sans le chemin du profil, le nom du PC, le nom du
  compte ni le titre de la fenêtre capturée ; "Ouvrir le zip" pour voir ce qui part. CLI
  `diagnostic --out`.
- Premier lancement guidé (seulement à la toute première ouverture) : vérifications (Windows,
  encodeur, WebView2, dossier des clips), écran à capturer en miniatures vivantes, micro et
  contenu de la piste 1, dossier des clips, durée et emplacement du replay (mémoire ou disque),
  raccourci de sauvegarde, puis un vrai clip de test ; "Passer la configuration" garde les
  réglages par défaut.
- README utilisateur en anglais (`README.md`) et en français (`README.fr.md`) : installation,
  SmartScreen, raccourcis, FAQ (plein écran exclusif, Minecraft Java, anti-triches, GPU à fond,
  pistes dans Resolve, diagnostic), captures faites dans l'app isolée par
  `scripts/readme-screenshots.ps1`.
- Feuille de route publique (`ROADMAP.md`, `ROADMAP.fr.md`) : compatibilité sur plus de
  systèmes, encodage par le processeur, autres pistes.
- Mises à jour : recherche au démarrage puis toutes les 6 h, alerte quand une version sort,
  Réglages → Général → Mises à jour avec les notes de version et "Installer et redémarrer"
  (signature vérifiée, refusé pendant un enregistrement).
- Workflow de release : un tag `vX.Y.Z` construit et signe l'installeur, puis prépare une
  release brouillon avec `latest.json` et les notes du CHANGELOG.
- Revue finale de la V1 : chaque exigence de la SPEC avec sa
  preuve ; bancs `shared-encoder.ps1` (un seul encodeur pour le replay et l'enregistrement).

### Changé
- Nouveau logo : un triangle de lecture découpé en trois bandes, les pistes séparées qui jouent
  ensemble ; icônes de l'appli, de l'installeur et de la zone de notification régénérées.
- Premier lancement en questions : une question à la fois avec de grandes réponses cliquables
  (écran, micro, piste 1, durée et stockage du replay, dossier, raccourci), au clavier aussi ;
  les vérifications ne s'affichent qu'en cas de problème ; récapitulatif où chaque réponse se
  modifie avant le clip de test.
- Notes de release générées automatiquement à partir des PR mergées, classées par type
  (fonctionnalités, corrections, performances, documentation, maintenance).
- README anglais et français restructurés : logo, badges, sommaire, configuration requise,
  contribution.

### Corrigé
- Minecraft Java en plein écran (F11) : l'alerte "plein écran exclusif" donne la solution qui
  marche (fenêtre agrandie ou mod de plein écran sans bordure), et la FAQ du README aussi.
- Sans encodeur matériel : le message ne se coupe plus au milieu d'un mot au premier lancement
  et se lit d'une traite dans l'alerte de l'accueil.
- L'écran choisi pour la capture est retrouvé même quand Windows renumérote ses écrans
  (`\\.\DISPLAY1`, `2`...) : il est mémorisé par le chemin stable du moniteur ; un écran débranché
  n'est jamais remplacé par un autre.
- Windows requis : Windows 11 (le build 20348 de la capture audio par appli n'existe pas en
  Windows 10 grand public) ; sur un Windows trop ancien, une alerte le dit dès le démarrage.
- Une appli lancée en plusieurs instances indépendantes (ex. deux Vesktop) : sa piste était
  muette quand le son passait par l'autre instance. Toutes les instances sont maintenant
  capturées et additionnées sur la piste, y compris celles lancées après le démarrage.
- Jeu qui prend tout le GPU : la capture ne prend plus des secondes de retard ; les images
  manquées répètent la dernière, le son reste aligné.
- Une alerte de capture (G-Sync, GPU, plein écran exclusif) disparaît quand sa cause disparaît
  ou que la capture redémarre.
- Activer ou couper le HDR de l'écran pendant une capture : elle repart d'elle-même au bon
  format au lieu de garder des couleurs fausses jusqu'au prochain armement.
- Arrêter puis relancer la capture dans la même session ne fait plus planter PalaClips.
- Replay : ~110 Mo de mémoire en moins (encodeur NVIDIA réglé plus sobrement, qualité
  identique sur une partie de Fortnite).
- Estimation de la RAM du replay plus juste : elle compte les secondes de marge du tampon et
  sa surcharge réelle.
- Piste "Jeu" : elle suit le jeu (dernière appli en plein écran ou sans bordure, l'appli de
  la fenêtre capturée, ou le processus choisi) au lieu de passer sur Discord, le navigateur
  ou le terminal à chaque Alt+Tab.
- Écran SDR avec gestion automatique des couleurs : il n'est plus pris pour un écran HDR.
- Écran HDR : les hautes lumières (ciel, soleil, explosions) gardent leurs détails et leur
  couleur au lieu de virer au blanc uniforme.
- Capture à 240 i/s : plus de retard au démarrage (première image encodée avant le départ de
  l'horloge).
- Audio : une sortie sur laquelle rien ne joue (Windows n'envoie alors aucune donnée) produit
  quand même une piste continue de silence, au lieu d'attendre la fin de la capture.
