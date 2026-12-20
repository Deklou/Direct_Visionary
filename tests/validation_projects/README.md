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

Le script crée `Visionary_Validation` sur le Bureau et affiche le chemin du nouveau `modproject.json` (`Visionary_Validation/ledge-hogging/modproject.json` pour le premier essai). Les copies suivantes portent un suffixe `-2`, `-3`, etc., sans écraser les précédentes. `-OutputRoot` permet de choisir un autre dossier. Ouvrir cette copie depuis Project Hub → Open ; ne jamais ouvrir directement la référence Git (autosave). Sauvegarder le projet personnel avant de changer de projet. Le script ne compile, ne déploie et ne modifie pas Ryujinx. Les copies restent sur le Bureau tant que l’utilisateur ne les supprime pas.

## Scénarios

| Cas | Vérification |
|---|---|
| `vanilla` | Roster → Mechanics : ledge hogging et options de wavedash désactivés, traction 100 %, aucune exception par fighter. Vérifier le retour au comportement natif après avoir chargé un projet de test actif. |
| `ledge-hogging` | Même situation, rebord occupé : refus de la prise directe. Rebord libre : récupération normale. Byleth : vérifier l'alternative murale lorsque la géométrie le permet ; Joker sans Arsène : vérifier le comportement du grappin, puis la libération. Herbizarre, Joker et Min Min : voir les tests ciblés ci-dessous. Comparer avec `vanilla`. Wavedash inchangé. |
| `wavedash-banjo` | Banjo uniquement : Ignore Staling actif. Faire des esquives directionnelles répétées en wavedash comparable (même angle et position de départ), comparer au même fighter dans `vanilla`. Mario comme contrôle : option inactive. Ledge hogging désactivé. |
| `wavedash-global` | All fighters : Edge cancel actif par défaut. Sélectionner All fighters dans Mechanics, changer de fighter sur la page principale puis dans Traits et vérifier que Mechanics reste sur All fighters. Choisir Mario dans Mechanics : synchronisation rétablie, réglages globaux hérités. Banjo conserve son override (Ignore Staling actif, Edge cancel inactif). Ledge hogging désactivé. |

Utiliser le NRO live compatible déjà validé, Smash Ultimate 13.0.5 sur Ryujinx BSD, connexion active, sans export ni installation de mods. Vérifier que les sous-systèmes testés ne sont pas désactivés dans la configuration existante. Ne pas modifier off.txt pour ces tests. Recharger le projet personnel ou `vanilla` à la fin ; ne pas écraser les projets personnels. Les comportements ci-dessus sont les résultats attendus, pas une nouvelle validation en jeu.

Pour une nouvelle fonctionnalité, ajouter uniquement des projets ciblés (activé, référence/contrôle, cas limite pertinent), préciser les résultats observables, et ajouter des assertions de persistance et de règles runtime dans les tests Rust. Ne pas inventer de bindings ou de captures de jeu. Aucun fichier provenant du dump ni chemin personnel.

## Priorité au Up B aérien

Ouvrir la copie de validation `ledge-hogging` sans autres règles, sur Ryujinx BSD. Tester en entraînement puis en combat normal.

- Herbizarre, Joker sans Arsène et Min Min : attendre la fin de l'intangibilité de l'adversaire immobile au rebord. Faire face au terrain et utiliser le Up B depuis le vide, à portée de l'attaque. L'attaque doit avoir la priorité si le contact est prédit.
- Refaire en s'écartant horizontalement, toujours à portée du grappin mais hors de la trajectoire offensive. Le grappin doit accrocher le rebord et attendre.
- Contrôler le rebord libre, l'option OFF (`vanilla`), ainsi que Byleth, Samus sans armure, Marie et les Zairs : comportement inchangé.

Pour Joker sans Arsène et Min Min, refaire ces essais en dérivant vers le terrain puis en s'en éloignant. Avec Joker, essayer aussi depuis plus bas pour viser avec la pointe en fin d'extension. Signaler toute attaque dans le vide qui fait perdre une prise possible alors que l'adversaire reste accroché et vulnérable. Vérifier la présence de `LEDGE_HOG enabled=true tether=scoped-v3` à l'activation dans le journal.

La prédiction ne garantit pas chaque contact. Elle couvre Herbizarre vers l'avant ou neutre, Joker sans Arsène (frames 19 à 22) et Min Min (départ aérien standard, déplacement estimé et rayon selon le bras). Les poses inconnues, tailles et timings non standard et changements de géométrie offensive conservent le comportement précédent. Aucun changement de hitbox ni de timer.

### Projet personnalisé

- Refaire le test proche et éloigné avec Ledge Hogging activé dans le projet habituel. Des règles sur un autre combattant, costume ou coup, ou un changement de dégâts ou de son seul, doivent laisser la prédiction active.
- Vérifier sur une copie que modifier la portée ou la durée de l’attaque du Up B concerné conserve le grappin. Pour Min Min, vérifier le démarrage et le mouvement suivant.
- En équipe, un allié au rebord avec dégâts alliés désactivés ne doit pas déclencher la priorité offensive. Avec dégâts alliés activés, appliquer la même prédiction que pour un adversaire.
- Joker utilise les changements appliqués de gravité, vitesse de chute et freinage horizontal. Pour Herbizarre et Min Min, une modification effective de ces paramètres conserve le grappin.
