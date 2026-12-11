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

Fichiers SD : `movement_probe/boot.txt`, `movement_probe/movement_v4.csv`. Les CSV v1/v2/v3 sont conservés. Les lignes sont écrites à la fin de chaque attaque. Tester sans Visionary ni autres plugins de gameplay, avec Skyline, NRO Hook et Smashline 2 installés.

V1 : 46 essais / 636 mesures. V2 : 80 essais / 1227 mesures ; vitesses X/Y, gravité, vitesse stable et accélération X confirmées sur Mario. 47 restaurations en cours d'attaque et 2 sorties par atterrissage avec valeur encore modifiée. V3 : 85 essais / 1352 mesures ; stall, suspension, désactivation, limite Y et frein aérien mesurés. 52/53 restaurations, essai 79 : situation sol mais statut/mouvement/type cinétique inchangés. Le frein aérien n'est pas la friction au sol.

## V4

| D-pad | Dair (réinitialisations) | Dash attack ou Up B (MOTION) |
|---|---|---|
| Aucune | Référence | Référence |
| Haut | Type AIR_STOP | Multiplicateur de vitesse MOTION ×2 |
| Droite | Reset GRAVITY, vitesse Y +1 | Angle MOTION +0,35 (unité native) |
| Bas | Type MOTION_AIR | Invalide |
| Gauche | Type FALL | Invalide |

Les changements de type et le reset sont ponctuels, uniquement depuis MOTION_FALL en ATTACK_AIR. Le moteur peut réinitialiser plusieurs paramètres ; aucun retour forcé au type précédent. Comparer les énergies et le retour au comportement normal au prochain statut. Pour les deux essais MOTION, l'énergie doit être active ; si sa contribution est nulle, la modification du champ seule ne valide pas le déplacement. Up B : commencer assez tôt pour que le callback observe la frame 12 ; le mouvement peut changer avant la restauration.

V4 ajoute la restauration sur sortie de situation tant que statut, mouvement, identité, type cinétique, adresse et valeur correspondent encore. Tester aussi Bair gauche avec atterrissage entre les frames 12 et 22 (cas V3). Pas de restauration dans un nouveau statut, pas de réutilisation de pointeur. V4 non compilée et non validée en jeu.
