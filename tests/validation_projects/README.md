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
| `ledge-hogging` | Même situation, rebord occupé : refus de la prise directe. Rebord libre : récupération normale. Byleth : vérifier l'alternative murale lorsque la géométrie le permet ; Joker sans Arsène : vérifier le comportement du grappin, puis la libération. Prototype Samus sans armure : voir le test ciblé ci-dessous. Comparer avec `vanilla`. Wavedash inchangé. |
| `wavedash-banjo` | Banjo uniquement : Ignore Staling actif. Faire des esquives directionnelles répétées en wavedash comparable (même angle et position de départ), comparer au même fighter dans `vanilla`. Mario comme contrôle : option inactive. Ledge hogging désactivé. |
| `wavedash-global` | All fighters : Edge cancel actif par défaut. Sélectionner All fighters dans Mechanics, changer de fighter sur la page principale puis dans Traits et vérifier que Mechanics reste sur All fighters. Choisir Mario dans Mechanics : synchronisation rétablie, réglages globaux hérités. Banjo conserve son override (Ignore Staling actif, Edge cancel inactif). Ledge hogging désactivé. |

Utiliser le NRO live compatible déjà validé, Smash Ultimate 13.0.5 sur Ryujinx BSD, connexion active, sans export ni installation de mods. Vérifier que les sous-systèmes testés ne sont pas désactivés dans la configuration existante. Ne pas modifier off.txt pour ces tests. Recharger le projet personnel ou `vanilla` à la fin ; ne pas écraser les projets personnels. Les comportements ci-dessus sont les résultats attendus, pas une nouvelle validation en jeu.

Pour une nouvelle fonctionnalité, ajouter uniquement des projets ciblés (activé, référence/contrôle, cas limite pertinent), préciser les résultats observables, et ajouter des assertions de persistance et de règles runtime dans les tests Rust. Ne pas inventer de bindings ou de captures de jeu. Aucun fichier provenant du dump ni chemin personnel.

## Prototype : Side B de Samus sans armure

Utiliser la copie `ledge-hogging`, sans autres règles, sur Ryujinx BSD en entraînement, avec le NRO de la branche test. Faire tenir Mario au rebord assez longtemps pour que son intangibilité expire. Tester le Side B aérien depuis deux distances et des hauteurs différentes ; le grappin doit attendre si le joueur n’est pas à portée, et l’attaque doit se poursuivre si le chevauchement est prédit. Répéter de l’autre côté ; tester aussi le rebord libre, le rebord occupé encore intangible et le projet `vanilla`. Si possible faire le même Side B en maintenant B au lieu de le relâcher. Vérifier visuellement les coups réellement portés et le comportement de la remontée. Conserver les lignes `TETHER_ZSS` de `sdcard/slight/diag.txt` (maximum 160 par boot) avec la description des essais. Un résultat `decision=attack` indique une prédiction et non un hit confirmé. Le prototype n'agit qu'en entraînement avec le projet sans autres règles ; en cas de géométrie ou timing incertains il conserve le comportement actuel. Ne pas modifier off.txt. Aucun nouveau projet JSON nécessaire.
