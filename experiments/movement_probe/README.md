# Movement probe

NRO autonome de diagnostic des vitesses cinétiques de Smash Ultimate 13.0.5.

- Dépendances : Skyline, NRO Hook et Smashline 2 déjà utilisés dans l'environnement Ryujinx BSD ; aucun lien avec Visionary.
- Compilation WSL depuis ce dossier : `cargo skyline build --release --locked`. Sortie attendue : `target/aarch64-skyline-switch/release/libmovement_probe.nro`. Pas de déploiement automatique.
- Test : entraînement, Mario J1 (costume vanilla), Nair en plein saut, sans toucher le mannequin. Maintenir une direction de la croix après le début du Nair et avant la frame moteur 12 (frame 13 de l'éditeur). Sans direction : baseline.

| Croix | Test unique |
|---|---|
| Aucune | Mesure seule |
| Haut | Vitesse Y de GRAVITY = +2 |
| Droite | Ajout X +1, Y +2 |
| Bas | clear_speed_all |
| Gauche | Inversion X de CONTROL et Y de GRAVITY |

Une seule direction par Nair ; plusieurs directions détectées annulent l'écriture. Les paramètres persistants ne sont pas modifiés. Le plugin ne rétablit pas artificiellement l'élan : le moteur poursuit normalement son calcul. L'affectation directe X, les vitesses stables, la gravité persistante et les cas spéciaux sont hors de ce premier lot.

Sorties SD : `movement_probe/boot.txt`, `movement_probe/velocity.csv`. Les échantillons avant/après et les frames suivantes sont écrits à la sortie du Nair. Les mesures distinguent MAIN, ALL, GRAVITY et CONTROL. Un résultat `called` signifie que l'appel natif est exécuté, pas que l'effet a été validé en jeu.

Le NRO doit être testé sans Visionary ni autres plugins de gameplay, sans modifier ou supprimer les installations existantes. Garder les dépendances de chargement.
