# Ear : plan de développement

Voir [decisions.md](decisions.md) pour le contexte et les choix de départ.

## Architecture cible

```
ear/
├── crates/
│   ├── ear-patch/    # Description du graphe : nœuds, ports, câbles, paramètres (serde)
│   ├── ear-engine/   # Compilation du patch en graphe exécutable, DSP, temps réel
│   ├── ear-ui/       # Éditeur de nœuds (egui + egui-snarl)
│   └── ear-plugin/   # Enveloppe nih-plug : CLAP, VST3, autonome
└── docs/
```

Flux de données :

1. L'interface modifie un `Patch` (`ear-patch`).
2. Le `Patch` est compilé hors du thread audio en un graphe exécutable
   (ordre topologique, tampons pré-alloués).
3. Le graphe compilé est transmis au thread audio par un canal sans verrou ;
   l'ancien est libéré hors du thread audio.
4. Les changements de paramètres passent par des messages, sans recompilation.

Règle absolue dans le thread audio : ni allocation, ni verrou, ni E/S.

## Jalon 1 : prototype jouable dans un DAW

Objectif : valider le moteur, le remplacement du graphe à chaud et la
sensation de l'éditeur avant d'investir dans le reste.

### Étape 0 : socle du projet

- [x] Workspace Cargo avec les quatre crates
- [x] CI (build, `cargo test`, `clippy`, `rustfmt`) sur Linux, macOS, Windows
- [x] Choix de la licence : GPLv3 (voir « Points à trancher »)

### Étape 1 : modèle de patch (`ear-patch`)

- [x] Types `Patch`, `Node`, `Port`, `Cable`, `Param` avec identifiants stables
- [x] Validation : types de ports compatibles, absence de cycle sans retard
- [x] Sérialisation et désérialisation, avec un numéro de version du format
- [x] Tests unitaires de validation et d'aller-retour de sérialisation

### Étape 2 : moteur audio (`ear-engine`)

- [x] Compilation `Patch` → graphe exécutable
- [x] Six modules : oscillateur, filtre, enveloppe ADSR, LFO, VCA, sortie
- [x] Remplacement du graphe à chaud, sans clic audible
- [x] Rendu hors ligne vers un fichier WAV pour les tests
- [x] Tests : rendu déterministe d'un patch de référence, absence
      d'allocation dans le thread audio

### Étape 3 : enveloppe plugin (`ear-plugin`)

- [x] Plugin `nih-plug` exporté en CLAP, VST3 et autonome
- [x] Entrée MIDI (note on/off) vers les enveloppes et oscillateurs, par un
      module « Clavier » câblé dans le graphe
- [x] État du plugin = patch sérialisé (sauvegardé avec le projet du DAW)
- [ ] Vérifié dans au moins deux DAW (par exemple Reaper et Bitwig) : reste à
      faire à la main, aucun hôte CLAP ou VST3 n'était disponible lors du
      développement

### Étape 4 : éditeur de nœuds (`ear-ui`)

- [x] Ajout, suppression et déplacement de modules
- [x] Câblage à la souris, avec refus des connexions invalides
- [x] Potentiomètres sur chaque module, liés aux paramètres
- [x] Annuler / refaire (historique de patchs ou de commandes)
- [x] Sauvegarde et chargement de presets

**Critère de fin du jalon 1** : dans un DAW, un musicien crée un son simple
(oscillateur → filtre → VCA piloté par une enveloppe), le joue au clavier MIDI,
modifie le câblage pendant la lecture sans coupure, et retrouve son patch en
rouvrant le projet.

État : les étapes 0 à 4 sont codées et couvertes par des tests automatiques
(moteur, remplacement à chaud, persistance, logique de l'éditeur). Le critère
ci-dessus reste à valider à la main dans un DAW, de même que l'ergonomie de
l'éditeur à l'écran.

## Jalon 2 : instrument utilisable

- [x] Polyphonie (allocation de voix, mode mono / legato)
- [x] Modules supplémentaires : bruit, échantillonneur, délai, réverbe,
  distorsion, mixeur, utilitaires mathématiques
- [x] Séquenceur à pas sous forme de nœud, synchronisé sur le tempo du DAW
- [x] Macros : exposer quelques paramètres au DAW pour l'automation
- [x] Bibliothèque de presets fournie

## Jalon 3 : finition et ouverture

- [x] Piano roll intégré (module monophonique, boucle de 1 à 4 mesures)
- [x] Sous-patchs (un groupe de nœuds devient un module réutilisable)
- [x] Visualisation sur les câbles (niveau) et module « Oscilloscope »
- [x] Évaluation de `Vizia` ou d'un rendu sur mesure pour un look « instrument » :
  voir [evaluation-interface.md](evaluation-interface.md)
- [x] Mode script pour utilisateurs avancés, qui produit le même `Patch`

État des jalons 2 et 3 : tout est codé et couvert par des tests automatiques,
mais rien n'a encore été essayé à la main dans un DAW ni à l'écran. Restent
à vérifier ainsi : l'automation des macros par l'hôte, la synchronisation du
séquenceur et du piano roll sur le tempo, et l'ergonomie des nouveaux
modules dans l'éditeur.

## Points à trancher

- **Granularité des modules** : modules de haut niveau façon Eurorack, ou
  primitives plus fines. Le public visé pousse vers le haut niveau.
- **Nom définitif** du projet et des crates.
