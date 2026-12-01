# Évaluation : Vizia ou rendu sur mesure ?

Le jalon 3 prévoyait d'évaluer `Vizia`, ou un rendu sur mesure, pour donner à
l'éditeur un air d'instrument plutôt que d'outil. Ce document rend compte de
cette évaluation et de la décision prise.

**Portée.** C'est une évaluation sur pièces : lecture du code de `nih-plug`
et des crates publiées, et retour d'expérience sur l'éditeur egui écrit aux
jalons 1 à 3. Aucun prototype Vizia n'a été construit.

## Décision

**Rester sur egui, et dessiner nous-mêmes ce qui fait l'instrument.** Un
thème maison est appliqué dès maintenant. Vizia n'est pas retenu.

## Ce qui a été constaté

| Critère | egui + egui-snarl (actuel) | Vizia |
|---|---|---|
| Éditeur de nœuds prêt à l'emploi | Oui : `egui-snarl`, plus plusieurs autres crates | Aucune crate trouvée |
| Intégration à `nih-plug` | `nih_plug_egui`, egui 0.31 | `nih_plug_vizia`, sur une version de Vizia figée en mai 2024 |
| Contrôles d'instrument fournis | Aucun : potentiomètre, clavier, piano roll et oscilloscope sont dessinés à la main | Curseurs et vumètre liés aux paramètres de l'hôte |
| Style | Par code (`Visuals`), plus dessin libre | Feuilles de style à la CSS |
| Modèle | Mode immédiat : l'interface est redessinée à partir du patch | Réactif : il faut relier le patch à un modèle observable |

Trois points pèsent dans la décision.

1. **Le cœur de l'interface est l'éditeur de nœuds, et Vizia n'en a pas.**
   Il faudrait écrire le canevas, le zoom, les câbles, la sélection et le
   glisser-déposer des broches : c'est le travail que `egui-snarl` nous
   épargne, et la plus grosse part de l'éditeur.
2. **`nih_plug_vizia` suit une version ancienne de Vizia.** La dépendance de
   `nih-plug` pointe sur une branche corrigée datée de mai 2024, alors que
   Vizia publie depuis des versions 0.4. Les contrôles que cette intégration
   fournit (curseurs liés aux paramètres de l'hôte) servent peu ici : nos
   réglages vivent dans le patch, pas dans les paramètres de l'hôte.
3. **Le mode immédiat convient au principe du projet.** Le patch est la
   seule source de vérité ; egui le relit à chaque image, sans état
   d'interface à tenir en accord avec lui. Annuler, charger un preset ou
   restaurer l'état de l'hôte reviennent à remplacer le patch.

## Le rendu sur mesure, déjà en place

L'aspect « outil » d'egui tient surtout à ses contrôles par défaut. Or tout
ce qui se manipule comme un instrument est déjà dessiné à la main, dans
`ear-ui` :

- potentiomètres (`knob.rs`) ;
- clavier de piano (`keys.rs`) ;
- grille du piano roll (`roll.rs`) ;
- écran de l'oscilloscope (`scope.rs`) ;
- câbles colorés selon le niveau du signal (`viewer.rs`).

S'y ajoute un thème (`theme.rs`) : fond sombre, modules en relief, accent
orangé. La voie retenue est donc de continuer dans ce sens, contrôle par
contrôle, plutôt que de changer de bibliothèque.

## Limites connues d'egui, à surveiller

- **Version figée.** `nih-plug` impose egui 0.31, donc `egui-snarl` 0.7.1,
  alors que les deux ont continué d'évoluer. Monter de version demande que
  `nih_plug_egui` suive, ou de maintenir notre propre couche de fenêtrage.
- **Texte et mise en page.** Pas de feuille de style : chaque ajustement
  d'espacement se fait en code.
- **Rendu continu.** L'éditeur se redessine à chaque image pour animer les
  niveaux ; c'est simple, mais ce n'est pas gratuit pour le processeur.

## Quand rouvrir la question

- Si `egui-snarl` devient un frein (performances sur de gros patchs, gestes
  impossibles à obtenir), écrire notre propre canevas de nœuds sur egui
  resterait moins coûteux que de changer de bibliothèque.
- Si Vizia gagne un éditeur de nœuds et une intégration à jour avec
  `nih-plug`, la comparaison mériterait un vrai prototype.

Dans les deux cas, `ear-ui` ne connaît que le patch : le remplacer ne touche
ni au moteur ni au plugin.
