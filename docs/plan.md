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

- [ ] Workspace Cargo avec les quatre crates
- [ ] CI (build, `cargo test`, `clippy`, `rustfmt`) sur Linux, macOS, Windows
- [ ] Choix de la licence (voir « Points à trancher »)

### Étape 1 : modèle de patch (`ear-patch`)

- [ ] Types `Patch`, `Node`, `Port`, `Cable`, `Param` avec identifiants stables
- [ ] Validation : types de ports compatibles, absence de cycle sans retard
- [ ] Sérialisation et désérialisation, avec un numéro de version du format
- [ ] Tests unitaires de validation et d'aller-retour de sérialisation

### Étape 2 : moteur audio (`ear-engine`)

- [ ] Compilation `Patch` → graphe exécutable
- [ ] Six modules : oscillateur, filtre, enveloppe ADSR, LFO, VCA, sortie
- [ ] Remplacement du graphe à chaud, sans clic audible
- [ ] Rendu hors ligne vers un fichier WAV pour les tests
- [ ] Tests : rendu déterministe d'un patch de référence, absence
      d'allocation dans le thread audio

### Étape 3 : enveloppe plugin (`ear-plugin`)

- [ ] Plugin `nih-plug` exporté en CLAP, VST3 et autonome
- [ ] Entrée MIDI (note on/off) vers les enveloppes et oscillateurs
- [ ] État du plugin = patch sérialisé (sauvegardé avec le projet du DAW)
- [ ] Vérifié dans au moins deux DAW (par exemple Reaper et Bitwig)

### Étape 4 : éditeur de nœuds (`ear-ui`)

- [ ] Ajout, suppression et déplacement de modules
- [ ] Câblage à la souris, avec refus des connexions invalides
- [ ] Potentiomètres sur chaque module, liés aux paramètres
- [ ] Annuler / refaire (historique de patchs ou de commandes)
- [ ] Sauvegarde et chargement de presets

**Critère de fin du jalon 1** : dans un DAW, un musicien crée un son simple
(oscillateur → filtre → VCA piloté par une enveloppe), le joue au clavier MIDI,
modifie le câblage pendant la lecture sans coupure, et retrouve son patch en
rouvrant le projet.

## Jalon 2 : instrument utilisable

- Polyphonie (allocation de voix, mode mono / legato)
- Modules supplémentaires : bruit, échantillonneur, délai, réverbe,
  distorsion, mixeur, utilitaires mathématiques
- Séquenceur à pas sous forme de nœud, synchronisé sur le tempo du DAW
- Macros : exposer quelques paramètres au DAW pour l'automation
- Bibliothèque de presets fournie

## Jalon 3 : finition et ouverture

- Piano roll intégré
- Sous-patchs (un groupe de nœuds devient un module réutilisable)
- Visualisation sur les câbles (niveau, oscilloscope)
- Évaluation de `Vizia` ou d'un rendu sur mesure pour un look « instrument »
- Mode script pour utilisateurs avancés, qui produit le même `Patch`

## Points à trancher

- **Licence** : les liaisons VST3 utilisées par `nih-plug` imposent la GPLv3
  pour les binaires VST3. Une licence propriétaire ou permissive impliquerait
  de ne distribuer que le format CLAP, ou de changer de liaison VST3.
  À vérifier avant de publier quoi que ce soit.
- **Modèle de polyphonie** : un graphe par voix (simple, coûteux) ou des
  nœuds polyphoniques (efficace, plus complexe). À décider avant le jalon 2.
- **Granularité des modules** : modules de haut niveau façon Eurorack, ou
  primitives plus fines. Le public visé pousse vers le haut niveau.
- **Nom définitif** du projet et des crates.
