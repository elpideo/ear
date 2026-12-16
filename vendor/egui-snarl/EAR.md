# egui-snarl 0.7.1, retouché pour Ear

Copie de [egui-snarl](https://github.com/zakarumych/egui-snarl) 0.7.1
(MIT ou Apache-2.0, voir les fichiers de licence), branchée par
`[patch.crates-io]` dans le `Cargo.toml` du workspace.

Trois retouches, marquées « Ajout d'Ear » dans le code.

`PinWireInfo::direction`. Une broche peut imposer la
direction dans laquelle ses câbles la quittent (vers le bas, par exemple,
pour une prise posée sur le bord bas d'un module) ; le câble est alors une
courbe de Bézier cubique tangente à cette direction. Sans direction, rien
ne change.

Ctrl + glisser sur le fond : le trait coupe les câbles qu'il traverse, par
`SnarlViewer::disconnect`. Un câble caché par un module n'est pas touché.

Une entrée sans contenu (une prise de réglage, posée sur le bord bas)
ne prend pas de place dans la colonne des entrées.
