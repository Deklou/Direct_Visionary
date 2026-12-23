# NRO 3 — suivi des scénarios, lots 1 à 3

Les tests de caractérisation reproduisent un défaut connu. Quand une correction arrive, remplacer l’attente correspondante par la garantie visée et garder les témoins positifs. Une suite verte ne signifie donc pas que tous les problèmes sont corrigés.

| Cas | Observation automatisée | Garantie à vérifier ensuite |
| --- | --- | --- |
| T01 | Une édition native ambiguë laisse le groupe installé intact. Le Live négocié conserve le combattant témoin, les autres ID et les costumes indépendants. | Vérifier le résultat en jeu et la génération réellement active après perte de confirmation. |
| T02 | Le mouvement seulement consulté conserve la vitesse installée de 1,5, avec ou sans édition ailleurs. Une vraie modification ne publie que son site. Deux appels natifs disjoints coexistent, y compris sur une partie des costumes. | Vérifier les vitesses observées en jeu et les interactions avec les autres commandes de temps. |
| T03 | Les phases générées enchaînent 2 et 3 vers 0 et 1 dans le même Part. Un conflit sur 0 suspend les 18 lignes autonomes sur la portée commune. En Live, les 18 lignes installées restent ensemble. Le témoin est conservé. | Vérifier l’historique des contacts et l’ordre des événements en jeu. |
| T04 | Deux fenêtres disjointes de son, de statut d’os ou de flag donnent 2 règles dans un paquet, 0 dans deux paquets et 1 en Live. | Distinguer les sites indépendants des opérations globales ou liées. |
| T05 | Le test de déconnexion du moteur vérifie quelles familles changent, l’échec du rappel de restauration et sa reprise. | Contrôler en jeu les verrous, temporisateurs et restaurations par objet. Le test ne simule aucun moteur natif. |
| T06 | Après G1 confirmée, le refus de G3 précède le succès de G2. L’éditeur reste sur G1 jusqu’à G4. Les tests de session couvrent doublons et changement de client. | Rendre la génération active interrogeable après perte de confirmation. |
| T07 | Le lecteur de règles tolère un champ inconnu. Sans signature, une règle ATTACK_IGNORE_THROW sélectionne aussi ATTACK au même ID. | Aligner la validation Live et autonome et contrôler la fonction. |
| T08 | Les 32 mouvements indépendants inversés ne suspendent plus un projet. Deux écritures du même hitlag f32 coexistent. Deux flottants voisins, deux clés entières et une inversion des appels dans le même mouvement restent distincts. Les 3 600 comparaisons par costume et mode restent actives. | Étendre les contrôles aux autres familles après étude de leurs dépendances. |
| T09 | Limite de 512 cancels vérifiée avant et après union dans les deux ordres, refus explicite puis retour sous la limite. | Vérifier aussi les coûts après expansion et l’état réellement installé. |
| T10 | Migration, reconstruction dans un nouvel éditeur, nouvelle sauvegarde et seconde ouverture. Les tests historiques couvrent séparément les anciens formats et l’identité au réexport. | Comparer les sorties complètes sur deux machines et après redémarrage. |

## Portée du lot 2

- Le Live et l’export comparent les sites de `FT_MOTION_RATE` à la source conservée. Une édition absente laisse agir le mod installé. Annuler la modification rétablit cet héritage. La restauration explicite du mouvement permet de prévisualiser la valeur de la source sur les seuls sites réinitialisés. Cette prévisualisation est temporaire et ne modifie pas le fichier enregistré.
- Seuls deux appels natifs de catégorie 9 dont les fenêtres complètes sont distinctes sont séparés. Une ambiguïté de position, un changement de structure ou un taux invalide empêche la publication du groupe de vitesses concerné. Les injections et les restaurations MotionModule restent liées.
- Le choix d’une valeur native ATTACK vise un combattant, ses costumes, un mouvement, un ID, une fonction, une fenêtre, une signature éventuelle et un champ. Une modification voisine le conserve. Changer la valeur ciblée ou perdre l’unicité du site annule le choix. Ces informations ne prouvent pas à elles seules la parenté de deux scripts.
- Le tri stable des règles de collision regroupe uniquement les couples combattant et mouvement. Aucun tri interne par ID, costume ou numéro de frame. Seuls les champs scalaires ATTACK lus en f32 sont comparés à cette précision. Les formats du projet et du protocole restent inchangés.

## Portée du lot 3

- Le planificateur réunit les opérations d’un ID par combattant, mouvement et costume. Il détecte les passages entre ID à partir des protections de durée qui se chevauchent chez un même auteur. Il suit les liens transitifs avant toute suppression. Deux Parts distincts explicitement encodés sur leurs injections restent séparés. En l’absence du Part natif, les protections simultanées sont liées par prudence. Cela peut suspendre des zones indépendantes. Les fichiers de projet et les manifestes restent inchangés.
- En autonome, un conflit sur un ID lié suspend les contributions concurrentes sur les seuls costumes communs. Les tests parcourent 255 sous-ensembles de c00 à c07 et les six ordres de chargement de trois paquets. Une priorité de champ ne permet pas de scinder une séquence.
- En Live, le moteur annonce `nro3_partial_attacks_v1`. L’éditeur répond par `partial_attacks_v1` dans une prévisualisation ordinaire. Une ambiguïté locale conserve la base du groupe et écarte aussi les ajouts, suppressions, durées, clears et modificateurs injectés associés. Le moteur reconstruit alors le plan et ses masques depuis la base, contrôle les attaques proposées et finales et valide l’ensemble avant publication. Le remplacement explicite d’un projet reste strict, car retirer son paquet modifie la base de comparaison. Un ancien éditeur ne reçoit aucun succès partiel. Un ancien moteur conserve son propre comportement.
- Après installation, `attack_conflicts` contient au plus 32 groupes détaillés et le nombre éventuel de groupes supplémentaires. Le menu Status signale le résultat partiel et précise les cibles conservées. Un refus ultérieur conserve le bilan de la dernière génération confirmée. T06 reste ouvert. Une confirmation indique que le moteur a installé le plan, sans prouver qu’une collision a eu lieu.
- Les erreurs de structure, de dépendance ou de capacité restent globales. La nouvelle analyse limite à un million la somme des visites par costume et du carré du nombre de protections par auteur, combattant, mouvement et costume. Les conflits des autres familles suivent toujours leurs règles existantes.

## Rejouer

Depuis la racine du dépôt, utiliser `cargo +stable test --locked nro3` pour les cas numérotés et `cargo +stable test --locked --test shared_runtime` pour inclure la restauration et les contrôles historiques du moteur. Les tests de prévisualisation et de restauration des valeurs natives font partie de la suite complète, à lancer avec `cargo +stable test --locked --no-fail-fast`.

Le rejeu privé facultatif lit un répertoire extérieur au dépôt désigné par `VISIONARY_NRO3_REPLAY`. Y placer deux manifestes autonomes complets sous les noms `a.json` (paquet en conflit) et `b.json` (paquet indépendant), puis les objets `nro2_live.rules` sous les noms `conflict.json` et `control.json`. Le témoin doit contenir au moins un autre combattant absent des deux paquets. Lancer `cargo +stable test --locked --test shared_runtime t01_replay_local -- --ignored`. Ce test compare les plans sans connexion au jeu.

Pour un essai en jeu, conserver la révision, le profil compilé, l’empreinte du binaire et le journal de la session. Le champ `build=nro3-…` donne le HEAD du dépôt lors de la compilation ou `unknown` sans information Git. Il ne décrit ni les modifications locales ni les options de compilation. En CI de PR, HEAD peut être le commit de fusion temporaire. La catégorie 9 est affichée sous `motion_rate`.
