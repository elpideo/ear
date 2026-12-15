# Ear : résumé des décisions de départ

Ce document résume la discussion qui a fixé l'orientation du projet.

## Objectif

Un logiciel de création sonore et musicale, écrit en Rust.

## Contexte retenu

| Question | Réponse |
|---|---|
| Public visé | Large public de musiciens (pas forcément codeurs) |
| Usage principal | Travail en studio (pas de performance live) |
| Plateforme | Native (pas de navigateur / WASM) |

## Interface : texte ou nœuds ?

Deux pistes étaient sur la table : un REPL de live coding à la Strudel, ou une
interface graphique à base de nœuds.

**Décision : interface graphique à nœuds.**

- Un public large de musiciens ne code pas ; le texte serait une barrière.
- Le principal atout du texte (la vitesse d'improvisation en live) ne compte
  pas en studio.
- Les nœuds offrent la manipulation directe : potentiomètres, câbles,
  découverte par exploration.

Nuance importante : les nœuds expriment bien le **flux de signal** (synthèse,
effets, modulation) mais mal le **temps musical**. Il faudra donc, en plus,
une vue temporelle (séquenceur à pas, puis piano roll), elle-même exposée
comme un nœud du graphe.

## Plugin plutôt qu'application autonome

**Décision : un plugin CLAP / VST3, avec une version autonome en bonus.**

- Les musiciens de studio travaillent déjà dans un DAW (Ableton, Logic,
  Reaper, Bitwig).
- Le DAW fournit timeline, enregistrement, mixage, MIDI et export : inutile de
  les réécrire.
- On se concentre sur ce qui distingue Ear : l'environnement de patch.
- On essaie un plugin ; on ne change pas de DAW.

Révision au jalon 5 : **application autonome d'abord**. L'utilisateur
travaille dans la version autonome, pas dans un DAW. Elle devient une
application à part entière (`ear-app`, binaire `ear`) au lieu de l'enveloppe
autonome de nih-plug, trop rigide : fréquence imposée, plantage quand la
taille des blocs change, aucun choix de périphérique dans l'interface. Elle
s'appuie sur `eframe` pour la fenêtre, `cpal` pour l'audio et `midir` pour le
MIDI. Ce que le DAW apportait est repris par des nœuds : la sortie audio se
choisit dans le module « Sortie », le clavier MIDI dans le module
« Clavier », et l'enregistrement passe par le module « Enregistreur ». Le
plugin reste, avec le même éditeur.

## Pile technique

| Couche | Choix | Raison |
|---|---|---|
| Plugin et audio | `nih-plug` | Référence en Rust : CLAP, VST3 et autonome |
| DSP | Nœuds maison (révisé à l'étape 2, voir plus bas) | État explicite, aucune allocation |
| Interface | `egui` + `egui-snarl` | Itération rapide sur l'éditeur de nœuds, intégré à `nih-plug` |
| Format de patch | Graphe sérialisé avec `serde` | Presets, annuler/refaire, partage |

Compromis connu : `egui` a un rendu « outil » plutôt qu'« instrument ».
`Vizia` donne un meilleur fini mais n'a pas d'éditeur de nœuds prêt à l'emploi.
L'architecture doit permettre d'en changer plus tard.

Révision à l'étape 2 du jalon 1 : `fundsp` était prévu pour démarrer, mais
les six premiers modules sont écrits à la main. Le remplacement du graphe à
chaud demande de recopier l'état de chaque nœud (phase, mémoire du filtre,
niveau d'enveloppe) de l'ancien graphe vers le nouveau, et le thread audio ne
doit jamais allouer : deux garanties simples à tenir avec un état explicite,
difficiles avec les nœuds opaques de `fundsp`. `fundsp` reste une option pour
des modules plus lourds (réverbe, par exemple).

## Principe d'architecture

Le **graphe sérialisé est la seule source de vérité**. Le moteur audio ne
connaît que lui ; l'interface ne fait que le lire et le modifier. Cela donne
les presets et le versionnement, et laisse la porte ouverte à un mode script
pour utilisateurs avancés, sans réarchitecture.

## Licence

**Décision : GPLv3 (ou ultérieure).**

Les liaisons VST3 utilisées par `nih-plug` imposent la GPLv3 aux binaires
VST3. Adopter cette licence pour tout le projet permet de distribuer les
formats CLAP et VST3 sans restriction.

## Instruments : une banque d'échantillons intégrée

**Décision : MuseScore_General (SF3, licence MIT), intégrée au binaire.**

General MIDI fixe les noms des 128 instruments, pas leurs sons. Les imiter
par synthèse aurait demandé 128 réglages à la main pour un résultat peu
crédible. La banque ajoute 40 Mo au dépôt et à chaque binaire ; en échange,
tout marche hors ligne et un patch sonne pareil partout.

La lecture est écrite dans le moteur : les synthétiseurs SoundFont existants
gèrent eux-mêmes leurs notes et leurs canaux, ce qui ne va pas avec des nœuds
polyphoniques à hauteur continue. Seul l'instrument choisi est décompressé,
sur des fils à part ; le thread audio lit chaque échantillon dès qu'il est
prêt, sans verrou. Un rendu hors ligne attend qu'ils le soient tous.

## Les notes passent par un nœud

**Décision : le clavier est un module du graphe.**

Au départ, les notes MIDI pilotaient d'office tous les oscillateurs et toutes
les enveloppes. Elles entrent maintenant par un module « Clavier », qui
représente à la fois le clavier MIDI et un clavier à l'écran, et dont les
sorties (hauteur, gate) se câblent comme n'importe quel signal. Rien n'est
implicite : ce qui joue une note est visible dans le patch.

Les patchs au format 1 sont convertis à la lecture : un clavier est ajouté et
câblé sur chaque oscillateur et chaque enveloppe, ce qui donne le même son.

## Modèle de polyphonie

**Décision : des nœuds polyphoniques, plutôt qu'un graphe par voix.**

Le nombre de voix se règle sur le module « Clavier » (1 à 8). À la
compilation, un nœud devient polyphonique s'il dépend d'une source de notes
à plusieurs voix : il reçoit alors un traitement et des tampons par voix.

Depuis le jalon 4, le piano roll (réglé sur plusieurs voix) et le séquenceur
(quand il joue un accord) sont aussi des sources à plusieurs voix. Le piano
roll répartit ses notes entre ses voix une fois pour toutes, à la
compilation. Le nombre de voix du clavier reste le sien : un clavier
monophonique le reste à côté d'un piano roll qui joue des accords. Les
autres restent uniques. Quand un nœud polyphonique alimente un nœud unique
(la sortie, un effet), ses voix sont additionnées.

Un graphe entier par voix aurait dupliqué les effets et les sources libres
(LFO, séquenceur) ; ici, seule la partie du patch qui dépend des notes est
multipliée. En monophonie, la dernière note a la priorité, avec un mode
legato ; en polyphonie, une note prend la voix relâchée depuis le plus
longtemps, ou à défaut la plus ancienne.

## Stéréo

**Décision : des câbles mono, la stéréo par paires de câbles.**

Un câble transporte toujours un seul signal, comme sur un synthétiseur
modulaire. La stéréo apparaît là où elle a un sens : la sortie générale a une
entrée gauche et une entrée droite, et les modules qui élargissent le son
(panoramique, réverbe, chorus) ont une sortie par canal.

Sans câble sur son entrée droite, la sortie générale envoie l'entrée gauche
des deux côtés : un patch mono reste centré, et les patchs existants sonnent
comme avant. De même, la sortie gauche d'un module stéréo garde l'identifiant
`out` et se câble seule comme une sortie mono.

Faire de chaque câble une paire de canaux aurait doublé le calcul de tout le
graphe, modulations comprises, pour des signaux identiques des deux côtés
dans la plupart des patchs.

**Le 5.1 suit la même règle : six câbles mono.** Le panoramique 5.1 a une
sortie par canal, la sortie 5.1 une entrée par canal, dans l'ordre des
fichiers WAV. Un son passe entre les deux haut-parleurs voisins de son angle,
à puissance constante, aux places de la recommandation UIT BS.775.

Le moteur calcule toujours six canaux ; un patch stéréo n'occupe que les deux
premiers. Pour un hôte ou une carte son stéréo, il les réduit à deux (centre
et arrières à -3 dB, sans le canal des graves), ce qui laisse un patch stéréo
intact à l'échantillon près.
