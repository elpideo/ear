# egui-snarl 0.7.1, retouché pour Ear

Copie de [egui-snarl](https://github.com/zakarumych/egui-snarl) 0.7.1
(MIT ou Apache-2.0, voir les fichiers de licence), branchée par
`[patch.crates-io]` dans le `Cargo.toml` du workspace.

Onze retouches, marquées « Ajout d'Ear » dans le code.

`PinWireInfo::direction`. Une broche peut imposer la
direction dans laquelle ses câbles la quittent (vers le bas, par exemple,
pour une prise posée sur le bord bas d'un module) ; le câble est alors une
courbe de Bézier cubique tangente à cette direction. Sans direction, rien
ne change.

Ctrl + glisser sur le fond : le trait coupe les câbles qu'il traverse, par
`SnarlViewer::disconnect`. Un câble caché par un module n'est pas touché.

Une entrée sans contenu (une prise de réglage, posée sur le bord bas)
ne prend pas de place dans la colonne des entrées.

`Snarl::forget_view` oublie le cadrage d'une vue : elle se replace à l'image
suivante sur l'ensemble des nœuds. Ce premier cadrage choisit maintenant
une échelle où tous les nœuds tiennent (l'original restait à l'échelle 1,
par un `min` mis pour un `max`).

`Snarl::center_view` place un point du graphe au milieu d'une vue, sans
changer son échelle : la frise d'Ear s'en sert pour montrer un module.

La molette sur le fond grossit ou réduit la vue autour du pointeur, sans
Ctrl. Sur un nœud, elle reste au nœud (un potentiomètre s'en sert).

`PinWireInfo::width` et `PinWireInfo::dash`. Une broche de sortie règle
l'épaisseur de ses câbles, en proportion de celle du style, et peut les
tracer en tirets : Ear dessine ainsi un câble de contrôle plus fin que
celui du son, et pointillé.

Un clic ou un glisser, sans touche, sur un nœud qui n'est pas dans la
sélection le sélectionne seul. Sur un nœud sélectionné, rien ne change : la
sélection se déplace ensemble.

`SnarlViewer::drop_wires_on_node`. Un câble lâché sur un nœud, hors de ses
broches, est remis au viewer : Ear ouvre ainsi le groupe sur lequel on le
lâche. Par défaut, le câble disparaît, comme avant.

`Snarl::set_selected_nodes` choisit les nœuds sélectionnés d'une vue : Ear
sélectionne ainsi les modules qu'il vient de coller.

`SnarlViewer::is_backdrop` met un nœud à l'arrière-plan : dessiné sous les
câbles et les autres nœuds, il n'est saisi que par sa barre de titre et
laisse ailleurs la main au fond. `draw_over_backdrop` dessine ce qui passe
par-dessus : Ear y place ses panneaux. Il s'en sert pour le module « Image ».
