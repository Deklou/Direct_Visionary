# Projets de validation

Les fichiers de ce dossier sont des entrées de test synthétiques, sans ressources du jeu. La CI les ouvre avec le vrai modèle `ModProjectFile` et vérifie leur persistance. Elle ne valide pas le gameplay.

Depuis la racine du dépôt, lister les scénarios :

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\validation.ps1
```

Créer une copie de travail (exemple) :

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\validation.ps1 -Case ledge-hogging
```

Le script affiche le chemin du nouveau `modproject.json` dans un dossier temporaire unique. Ouvrir cette copie depuis Project Hub → Open ; ne jamais ouvrir directement la référence Git (autosave). Sauvegarder le projet personnel avant de changer de projet. Le script ne compile, ne déploie et ne modifie pas Ryujinx. Les copies sont jetables et peuvent être supprimées par le nettoyage des fichiers temporaires de Windows.

## Scénarios

| Cas | Vérification |
|---|---|
| `vanilla` | Roster → Mechanics : ledge hogging et options de wavedash désactivés, traction 100 %, aucune exception par fighter. Vérifier le retour au comportement natif après avoir chargé un projet de test actif. |
| `ledge-hogging` | Même situation, rebord occupé : refus de la prise directe. Rebord libre : récupération normale. Byleth : vérifier l'alternative murale lorsque la géométrie le permet ; Joker sans Arsène : vérifier le comportement du grappin, puis la libération. Prototype Herbizarre : voir le test ciblé ci-dessous. Comparer avec `vanilla`. Wavedash inchangé. |
| `wavedash-banjo` | Banjo uniquement : Ignore Staling actif. Faire des esquives directionnelles répétées en wavedash comparable (même angle et position de départ), comparer au même fighter dans `vanilla`. Mario comme contrôle : option inactive. Ledge hogging désactivé. |
| `wavedash-global` | All fighters : Edge cancel actif par défaut. Sélectionner All fighters dans Mechanics, changer de fighter sur la page principale puis dans Traits et vérifier que Mechanics reste sur All fighters. Choisir Mario dans Mechanics : synchronisation rétablie, réglages globaux hérités. Banjo conserve son override (Ignore Staling actif, Edge cancel inactif). Ledge hogging désactivé. |

Utiliser le NRO live compatible déjà validé, Smash Ultimate 13.0.5 sur Ryujinx BSD, connexion active, sans export ni installation de mods. Vérifier que les sous-systèmes testés ne sont pas désactivés dans la configuration existante. Ne pas modifier off.txt pour ces tests. Recharger le projet personnel ou `vanilla` à la fin ; ne pas écraser les projets personnels. Les comportements ci-dessus sont les résultats attendus, pas une nouvelle validation en jeu.

Pour une nouvelle fonctionnalité, ajouter uniquement des projets ciblés (activé, référence/contrôle, cas limite pertinent), préciser les résultats observables, et ajouter des assertions de persistance et de règles runtime dans les tests Rust. Ne pas inventer de bindings ou de captures de jeu. Aucun fichier provenant du dump ni chemin personnel.

## Prototype conditionnel : Up B d'Herbizarre

Utiliser la copie `ledge-hogging` sans autres règles, sur Ryujinx BSD en entraînement. Pas de calibration : la géométrie des cinq hitboxes aux frames runtime 14-16 est mesurée à partir des diagnostics précédents, puis orientée selon le stick (paramètres vanilla 13.0.5 et rotation ajustée à partir des essais). Les dimensions sont une approximation conservatrice, pas une lecture anticipée de l'animation.

Mario accroché après expiration de son intangibilité : tester le Up B aérien d'Herbizarre proche, puis à la limite du grappin, avec input vertical ou orienté vers le rebord. Proche : si contact prédit avec marge, attaque native prioritaire ; hors portée ou incertitude : accrochage/attente rétablis. Tester aussi le rebord libre. Le stick orienté vers l'arrière n'est pas encore validé et conserve le comportement actuel. Les autres personnages et l'option OFF restent inchangés.

Conserver les lignes `TETHER_IVY` : decision=attack/wait, position relative, angle, score et raisons de refus. `probe_end` pour une décision offensive contient le hit flag et la variation de dégâts. Ne pas confondre le score avec un coup confirmé. Le prototype doit être validé en jeu avant toute fusion.
