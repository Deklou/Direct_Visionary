# Movement probe

NRO autonome de diagnostic des énergies cinétiques de Smash Ultimate 13.0.5.

Compilation WSL : `cargo skyline build --release`. Sortie : `target/aarch64-skyline-switch/release/libmovement_probe.nro`. Vérifier Cargo.lock inchangé.

Entraînement, Mario J1, mannequin immobile et éloigné. Maintenir une direction du D-pad après le début de l'attaque et avant la frame moteur 12. Une seule direction par attaque ; plusieurs directions annulent la sélection.

| D-pad | Nair | Uair | Fair | Bair |
|---|---|---|---|---|
| Aucune | Référence | Référence | Référence | Référence |
| Haut | Vitesse Y +2 | Demi-gravité | Stall (Y et accélération à 0) | Désactivation CONTROL |
| Droite | Ajout X/Y | Accélération X doublée | Suspension CONTROL | Accélération X doublée |
| Bas | Annulation X/Y | Vitesse stable Y 0,4 | Limite Y 0,5 | Vitesse stable Y 0,4 |
| Gauche | Inversion X/Y | Vitesse X +1,2 | Frein aérien CONTROL X 0,2 | Demi-gravité |

Les initialisations de vitesse sont tracées par pre_seed. Fair/Bair : garder le stick neutre pour le freinage, la suspension et la désactivation ; utiliser le stick horizontal pour tester l'accélération. Faire les essais normaux assez haut pour atteindre la frame 22, puis des essais avec atterrissage entre les frames 12 et 22.

Les paramètres persistants sont modifiés à la frame moteur 12 et restaurés à la frame 22. Un callback End Smashline tente la restauration avant l'appel natif de fin du statut, uniquement si le statut, le mouvement, l'objet, le type cinétique, l'énergie et la valeur modifiée correspondent encore. Ne jamais restaurer à l'aveugle dans un nouveau statut. Les phases before_end_restore/after_end_restore documentent le résultat ; une sortie sans restauration reste explicitement signalée. Réinitialiser l'entraînement avant de recommencer si un comportement persiste.

Fichiers SD : `movement_probe/boot.txt`, `movement_probe/movement_v3.csv`. Les CSV v1/v2 sont conservés. Les lignes sont écrites à la fin de chaque attaque. Tester sans Visionary ni autres plugins de gameplay, avec Skyline, NRO Hook et Smashline 2 installés.

V1 : 46 essais / 636 mesures. V2 : 80 essais / 1227 mesures ; vitesses X/Y, gravité, vitesse stable et accélération X confirmées sur Mario. 47 restaurations en cours d'attaque et 2 sorties par atterrissage avec valeur encore modifiée. V3 : compilation et validation en jeu à faire. Le frein aérien n'est pas la friction au sol.
