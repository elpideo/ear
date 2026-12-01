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

## Les notes passent par un nœud

**Décision : le clavier est un module du graphe.**

Au départ, les notes MIDI pilotaient d'office tous les oscillateurs et toutes
les enveloppes. Elles entrent maintenant par un module « Clavier », qui
représente à la fois le clavier MIDI et un clavier à l'écran, et dont les
sorties (hauteur, gate) se câblent comme n'importe quel signal. Rien n'est
implicite : ce qui joue une note est visible dans le patch.

Les patchs au format 1 sont convertis à la lecture : un clavier est ajouté et
câblé sur chaque oscillateur et chaque enveloppe, ce qui donne le même son.
