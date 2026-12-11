# Movement probe

NRO autonome de diagnostic des énergies cinétiques de Smash Ultimate 13.0.5.

Compilation WSL dans ce dossier : `cargo skyline build --release` (la version locale de cargo-skyline ne reconnaît pas --locked). Vérifier que Cargo.lock ne change pas. Sortie : `target/aarch64-skyline-switch/release/libmovement_probe.nro`.

Entraînement, Mario J1, mannequin immobile et éloigné. Maintenir une direction du D-pad après le début de l'attaque, avant la frame moteur 12. Une seule direction par attaque ; plusieurs directions annulent la sélection.

| D-pad | Nair (vitesses) | Uair (paramètres) |
|---|---|---|
| Aucune | Référence | Référence |
| Haut | Vitesse Y de GRAVITY = +2 | Accélération de GRAVITY divisée par 2 |
| Droite | Ajout X +1, Y +2 | Accélération CONTROL X (mul/add) doublée |
| Bas | Annulation des vitesses | Vitesse stable de chute ramenée à 0,4 (limite inchangée) |
| Gauche | Inversion X CONTROL / Y GRAVITY | Vitesse X CONTROL fixée à +1,2 |

Pour Bas/Gauche du Nair, une impulsion X +1 est ajoutée si CONTROL X est proche de zéro ; pour Bas du Uair, GRAVITY Y est initialisée à -0,3. Ces initialisations sont identifiées par la phase pre_seed ; les mesures before/after encadrent l'opération étudiée. Pour Droite du Uair, utiliser le stick horizontal après le départ de l'attaque.

Paramètres persistants : appliqués à la frame moteur 12, restauration à la frame 22 si le statut, le mouvement, l'énergie et la valeur modifiée sont toujours cohérents. En cas d'interruption, observation du nouveau statut sans réécriture inter-statut. Ne pas considérer une sortie interrompue comme restaurée sans lire les mesures. Réinitialiser l'entraînement avant de recommencer si un comportement persiste.

Fichiers SD : `movement_probe/boot.txt`, `movement_probe/movement_v2.csv`. Le CSV v1 n'est pas écrasé. Les lignes sont écrites à la fin de chaque attaque. Aucun déploiement automatique. Le test doit rester isolé de Visionary et des autres plugins de gameplay, avec Skyline, NRO Hook et Smashline 2 installés.

V1 : 46 essais, 636 mesures (Ryujinx BSD) : affectation Y, ajout X/Y, annulation et inversion Y confirmés dans le CSV ; X initial nul lors des tests d'annulation et d'inversion. V2 : compilation et validation en jeu à faire.
