# NRO 3 — suivi des scénarios, lots 1 à 7

## Clôture du 27 décembre 2026

Chantier clos après revue des essais de plusieurs versions sur Windows, Ryujinx 1.1.1403 BSD et Smash 13.0.5 (profil Live `acmd`). Chaque mesure conserve sa révision et ses paquets d’origine.

La validation automatique des 64 engagements sur une seule révision reste incomplète. Le [vérificateur de la #77](https://github.com/Deklou/Direct_Visionary/pull/77) présente les résultats de `--history` séparément, sans modifier `ready`.

- [Campagnes A à D et charge (#75)](https://github.com/Deklou/Direct_Visionary/pull/75). La revue retient 40 séances de `1e194e7` et les essais complémentaires sur `1be485b`, dont la réouverture du projet et le retour à la base. Avec deux combattants au repos sur `1e194e7`, le pilote a enregistré 1 696 installations et 106 retours à la base en un peu plus d’une heure.
- **Zelda B4** sur `1e194e7`. Au dernier impact du smash haut sur Bowser, les éclats orange apparaissent en Live et en autonome à +33 et +67 ms après le changement du compteur. Ils sont absents du témoin en magie native. Le joueur a confirmé séparément le son d’explosion. La première observation négative reste consignée.
- [Édition Live et annulation (#76)](https://github.com/Deklou/Direct_Visionary/pull/76) sur `52c9c4b`. Sur l’aérien haut de la Plante, **Damage** est passé de 10 à 5 puis à 10 avec **Undo**. Dans le même entraînement, Mario a pris 12, 6 puis 12 points.

Certaines fermetures de Ryujinx après capture ont renvoyé `0xC0000374`, y compris sans Visionary. La cause reste indéterminée. Cet incident a été mis de côté pour la clôture.

## En cas de régression

1. Relever la révision, le profil, les empreintes des binaires et les mods actifs.
2. Pour une édition Live sans effet, vérifier les conflits dans **Status**. Dans le journal de validation, retrouver le client et la génération installée au moment du coup. Vérifier ensuite le combattant, le costume, le mouvement et l’effet sur la cible.
3. Rejouer le scénario concerné selon le [protocole BSD](validation/README.md). Conserver les journaux et les sauvegardes hors dépôt.

## Scénarios de référence

Le [suivi des 23 constats](coverage.md#les-23-constats) distingue les preuves automatisées et les limites en jeu.

Les tests de caractérisation reproduisent un défaut connu. Quand une correction arrive, remplacer l’attente correspondante par la garantie visée et garder les témoins positifs. Une suite verte ne signifie donc pas que tous les problèmes sont corrigés.

| Cas | Observation automatisée | Contrôle complémentaire |
| --- | --- | --- |
| T01 | Une édition native ambiguë laisse le groupe installé intact. Le Live négocié conserve le combattant témoin, les autres ID et les costumes indépendants. | Vérifier le résultat en jeu et la génération réellement active après perte de confirmation. |
| T02 | Le mouvement seulement consulté conserve la vitesse installée de 1,5, avec ou sans édition ailleurs. Une vraie modification ne publie que son site. Deux appels natifs disjoints coexistent, y compris sur une partie des costumes. | Vérifier les vitesses observées en jeu et les interactions avec les autres commandes de temps. |
| T03 | Les phases générées enchaînent 2 et 3 vers 0 et 1 dans le même Part. Un conflit sur 0 suspend les 18 lignes autonomes sur la portée commune. En Live, les 18 lignes installées restent ensemble. Le témoin est conservé. | Vérifier l’historique des contacts et l’ordre des événements en jeu. |
| T04 | Deux sites indépendants de son, de statut d’os, de flag ou de vitesse donnent 2 règles dans un paquet, 2 dans deux paquets et 2 en Live. Les plages natives de plusieurs os ont chacune une restauration. | Comparer les appels et le retour au statut normal en jeu, y compris si le mouvement est interrompu. |
| T05 | Le test de déconnexion du moteur vérifie quelles familles changent, l’échec du rappel de restauration et sa reprise. | Contrôler en jeu les verrous, temporisateurs et restaurations par objet. Le test ne simule aucun moteur natif. |
| T06 | Après G1, G3 peut être refusée avant la publication de G2. L’éditeur conserve le refus de G3 et affiche G2. Une lecture retrouve l’état et les conflits si la confirmation manque. | Vérifier les délais sur le transport réel et la reprise en jeu. |
| T07 | Le décodeur refuse les champs inconnus de la règle de hitbox, des propriétés et de l’injection. La sélection native vérifie ATTACK et ATTACK_IGNORE_THROW même sans signature. | Vérifier les appels du jeu et les anciens paquets sans fonction. Les autres familles ont leur propre contrat. |
| T08 | Les 32 mouvements indépendants inversés ne suspendent plus un projet. Deux écritures du même hitlag f32 coexistent. Deux flottants voisins, deux clés entières et une inversion des appels dans le même mouvement restent distincts. Les 3 600 comparaisons par costume et mode restent actives. | Étendre les contrôles aux autres familles après étude de leurs dépendances. |
| T09 | Limites avant composition, union de traits et cancels, expansion des mouvements, enveloppe Live, chevauchement de capsules et échec d’installation simulé. | Mesurer la mémoire et le débit à forte charge en jeu. Le test de cardinalité seul ne valide pas les opérations métier. |
| T10 | Les exports V24 et V25 d’une édition de vitesse gardent la même identité et les mêmes règles après déplacement du dossier. Le moteur reconnaît le doublon. Une texture embarquée est relue après retrait de la source. | Comparer les sorties complètes sur deux machines et après redémarrage. |

## Portée du lot 2

- Le Live et l’export comparent les sites de `FT_MOTION_RATE` à la source conservée. Une édition absente laisse agir le mod installé. Annuler la modification rétablit cet héritage. La restauration explicite du mouvement permet de prévisualiser la valeur de la source sur les seuls sites réinitialisés. Cette prévisualisation est temporaire et ne modifie pas le fichier enregistré.
- Seuls deux appels natifs de catégorie 9 dont les fenêtres complètes sont distinctes sont séparés. Une ambiguïté de position, un changement de structure ou un taux invalide empêche la publication du groupe de vitesses concerné. Les injections et les restaurations MotionModule restent liées.
- Le choix d’une valeur native ATTACK vise un combattant, ses costumes, un mouvement, un ID, une fonction, une fenêtre, une signature éventuelle et un champ. Une modification voisine le conserve. Changer la valeur ciblée ou perdre l’unicité du site annule le choix. Ces informations ne prouvent pas à elles seules la parenté de deux scripts.
- Le tri stable des règles de collision regroupe uniquement les couples combattant et mouvement. Aucun tri interne par ID, costume ou numéro de frame. Seuls les champs scalaires ATTACK lus en f32 sont comparés à cette précision. Les formats du projet et du protocole restent inchangés.

## Portée du lot 3

- Le planificateur réunit les opérations d’un ID par combattant, mouvement et costume. Il détecte les passages entre ID à partir des protections de durée qui se chevauchent chez un même auteur. Il suit les liens transitifs avant toute suppression. Deux Parts distincts explicitement encodés sur leurs injections restent séparés. En l’absence du Part natif, les protections simultanées sont liées par prudence. Cela peut suspendre des zones indépendantes. Les fichiers de projet et les manifestes restent inchangés.
- En autonome, un conflit sur un ID lié suspend les contributions concurrentes sur les seuls costumes communs. Les tests parcourent 255 sous-ensembles de c00 à c07 et les six ordres de chargement de trois paquets. Une priorité de champ ne permet pas de scinder une séquence.
- En Live, le moteur annonce `nro3_partial_attacks_v1`. L’éditeur répond par `partial_attacks_v1` dans une prévisualisation ordinaire. Une ambiguïté locale conserve la base du groupe et écarte aussi les ajouts, suppressions, durées, clears et modificateurs injectés associés. Le moteur reconstruit alors le plan et ses masques depuis la base, contrôle les attaques proposées et finales et valide l’ensemble avant publication. Le remplacement explicite d’un projet reste strict, car retirer son paquet modifie la base de comparaison. Un ancien éditeur ne reçoit aucun succès partiel. Un ancien moteur conserve son propre comportement.
- Après installation, `attack_conflicts` contient au plus 32 groupes détaillés et le nombre éventuel de groupes supplémentaires. Le menu Status signale le résultat partiel et précise les cibles conservées. Un refus ultérieur conserve le bilan de la dernière génération confirmée. Une confirmation indique que le moteur a installé le plan, sans prouver qu’une collision a eu lieu.
- Les erreurs de structure, de dépendance ou de capacité restent globales. La nouvelle analyse limite à un million la somme des visites par costume et du carré du nombre de protections par auteur, combattant, mouvement et costume. Les conflits des autres familles suivent toujours leurs règles existantes.

## Portée du lot 4

Le moteur annonce `nro3_status_v1` à la connexion. Les réponses `Nro2Live` gardent leur numéro d’événement et transportent aussi `state`. Chaque révision décrit un seul client. La dernière génération examinée, la génération préparée, le dernier refus et la génération installée sont distincts. Zéro indique l’absence de génération. Les conflits et masques du bilan décrivent la version installée.

- Une rafale avant le service conserve la dernière demande. Une demande invalide ne retire pas une génération valide déjà prête. Le tick reste seul responsable de la publication et de la restauration. L’échec d’une publication conserve le dernier bilan installé. Les générations supplantées ne produisent pas chacune un accusé.
- Le bouton « Refresh Live status » interroge le moteur sans republier le projet. La requête contient uniquement `client` et `status_v1: true` dans `nro2_live`. Une réponse à la lecture porte le numéro d’événement zéro. Après cinq secondes sans confirmation, le client renouvelle automatiquement la lecture tant que l’état reste en attente. Une relecture ne compte pas comme échantillon de latence.
- Les révisions périmées, les anciens clients et les générations impossibles sont ignorés. Une confirmation de l’ancien projet reste identifiable comme telle. Une nouvelle connexion doit restaurer la base avant toute publication si l’ancienne couche était active. Avec un ancien moteur, seule la dernière confirmation reçue est connue.
- Le sélecteur traite une fonction ATTACK absente comme un ATTACK ordinaire. Une suppression ATTACK_IGNORE_THROW est désormais nommée même si sa signature n’est pas unique. Les anciens paquets sans ce nom ne peuvent pas identifier un appel ATTACK_IGNORE_THROW. Les phases et le format du projet restent inchangés. Le Live peut injecter ATTACK_IGNORE_THROW et programmer plusieurs ajouts historiques sur des frames distinctes, contrairement à l’export autonome.
- Les contrôles portent sur les entrées et sur la composition finale. Une famille invalide détectée par l’éditeur bloque la nouvelle publication au lieu de demander un effacement. Une liste vide volontaire reste autorisée. Les trames Live dépassant 2 Mio sont refusées quand le client et le numéro sont lisibles. Un message illisible sans destinataire fiable reste sans confirmation. Le client peut toujours interroger le moteur après rétablissement du canal.
- En cas d’échec global au démarrage, aucun candidat autonome incomplet n’est publié. Le menu signale les mods enregistrés sans base installée. Le Live peut alors fonctionner seul.

L’état confirme l’installation du plan par le pilote. Un effet peut encore attendre son prochain appel ACMD. Le protocole ne constitue ni un historique durable de toutes les demandes ni une observation des collisions. Les essais de déconnexion physique, de saturation réseau et de restauration des objets restent à mener en jeu.

## Portée du lot 5

- Sur la Plante, chaque os modifié doit avoir une plage native bornée, son propre retour à la normale et les appels d’origine aux frames prévues. Le plan conserve l’ordre des os de la source. Permuter des appels simultanés sur des os distincts ne suffit plus à produire une règle vide. L’export refuse toujours les cibles mixtes, les restaurations globales pour plusieurs os et les plages par os de Kirby.
- Le moteur distingue les os par combattant, costume, mouvement et cible. Il refuse deux plages sur le même os ou un mélange avec un index de groupe. Chaque plage conserve la commande atomique `HURT_RANGE_NATIVE`. La résolution de l’os vers une capsule unique et la restauration effective restent à observer sur BSD. Un ancien moteur peut refuser un paquet multi-os.
- Deux modifications natives de `HIT_NODE`, `PLAY_SE` ou `WorkModule::on_flag` doivent avoir des fenêtres disjointes et des clés distinctes. Les destinations communes ou croisées du son et des flags restent liées. Une séquence avec arrêt, restauration, injection ou même cible répétée chez un auteur reste groupée sur les costumes concernés. Un arrêt d’effet ne constitue pas un second spawn.
- Deux appels natifs de `MotionModule::set_rate` à des instants distincts peuvent coexister. Les restaurations d’Animation Speed restent liées. L’export refuse encore un conflit avec un réglage natif sur le même mouvement et les mêmes costumes, comme pour le multiplicateur natif de bouclier et Shieldstun.
- Le planificateur commun refuse une fraction sur un axe entier de `ADD_SPEED_NO_LIMIT`. Le Live signale la commande et conserve son dernier envoi. Le repli vers un script complet pour les phases ATTACK ambiguës dépend désormais du type de l’erreur. Les transitions explicites restent exclues de ce repli.

Les trois variantes isolées de la Plante donnent respectivement 9, 1 et 4 règles de collision en Live et à l’export. La première comprend cinq plages d’os. Le témoin Donkey Kong en donne 12. Rejeu local hors dépôt, sans compilation des scripts hybrides ni exécution des appels natifs. Les projets et les formats de transport sont inchangés.

## Lot 6 · État par combattant

Un changement de costume voisin, de règle indépendante ou d’ordre de publication doit préserver les temporisateurs et les verrous encore applicables. Le contact d’une attaque reste mémorisé tant que son observation OnWhiff est active. Une impulsion modifiée attend la prochaine exécution du coup. Une modification horizontale indépendante conserve le stall en cours.

Pour une plage `HURT_RANGE_NATIVE`, le pilote suit les écritures confirmées par objet et capsule. Le retrait anticipé rend la valeur observée avant l’écriture. La fin de la plage commune ramène au statut normal. Un nouvel appel natif redéfinit la référence. Un changement d’identité, de statut, de mouvement, un recul de frame ou une autre valeur lue annule la restitution. Une géométrie inchangée conserve sa sauvegarde. Un os désactivé peut concerner plusieurs capsules, dont seules celles passées à OFF par le pilote sont à rétablir.

T05 sur BSD 13.0.5, à vérifier avec un deuxième combattant témoin et le profil réduit.

1. Pendant le stall ou le verrou aérien du premier, changer une règle du second, puis inverser les rôles. Vérifier la durée, la réutilisation après atterrissage et le retour à la base après déconnexion.
2. Sur la Plante, retirer un os puis le dernier pendant la plage active. Vérifier la valeur native à la reprise, les autres os et le coup suivant. Refaire avec interruption et réapparition. Un retrait reçu après la fin de la plage ne valide pas ce cas.
3. Vérifier une attaque ayant touché puis une attaque manquée, une seule injection pendant le hitlag et le réarmement au coup suivant. Relever build, génération appliquée, combattant, costume, mouvement et frame.
4. Sur le smash avant de Mario, passer de la continuation à la nouvelle frappe après le retrait final, puis inverser. Les ID doivent rester inactifs jusqu’au coup suivant. Vérifier aussi la première activation après un projet vide, sans réinjection tardive dans le journal. Une phase franchie en sautant des frames doit encore partir.
5. Pour la marche de Ganondorf, comparer la vitesse horizontale stabilisée et le déplacement en 00, à 0,2 et à 4, puis après déconnexion. La trace du paramètre natif précède la correction et peut rester à 0,767. Maintenir une marche pendant chaque bascule, y compris le retour en 00. Comparer les trois rapports de vitesse de la même instance (rapide, moyenne, lente) avant et après, puis au départ suivant. Le jeu peut limiter la vitesse obtenue.

Le contrôle automatique couvre les décisions de conservation et de restitution. Il ne prouve ni le passage dans les callbacks sur BSD ni la lecture effective des capsules. Il ne distingue pas deux écritures identiques sans appel observé, ou une recréation sans changement observable. Les anciens endpoints isolés ne fournissent pas de plage complète.

## Lot 7 · Identité et contrôle des mods installés

Le remplacement Live est bloqué si l’identité du projet change ou devient illisible. Le contrôle des dossiers compare les groupes de scripts, même pour un mod isolé, et vérifie chaque config.json dans son propre dossier. Pour les anciens mods sans groupes, la portée reste inconnue. Seul le bilan Live indique quels mods ont été enregistrés.

## Rejouer

Voir la [matrice de couverture et les campagnes de mutations](coverage.md).

Depuis la racine du dépôt, utiliser `cargo +stable test --locked nro3` pour les cas numérotés et `cargo +stable test --locked --test shared_runtime` pour inclure la restauration et les contrôles historiques du moteur. Les tests de prévisualisation et de restauration des valeurs natives font partie de la suite complète, à lancer avec `cargo +stable test --locked --no-fail-fast`.

Le rejeu privé facultatif lit un répertoire extérieur au dépôt désigné par `VISIONARY_NRO3_REPLAY`. Y placer deux manifestes autonomes complets sous les noms `a.json` (paquet en conflit) et `b.json` (paquet indépendant), puis les objets `nro2_live.rules` sous les noms `conflict.json` et `control.json`. Le témoin doit contenir au moins un autre combattant absent des deux paquets. Lancer `cargo +stable test --locked --test shared_runtime t01_replay_local -- --ignored`. Ce test compare les plans sans connexion au jeu.

Pour un essai en jeu, conserver la révision, le profil compilé, l’empreinte du binaire et le journal de la session. Le champ `build=nro3-…` donne le HEAD du dépôt lors de la compilation ou `unknown` sans information Git. Il ne décrit ni les modifications locales ni les options de compilation. En CI de PR, HEAD peut être le commit de fusion temporaire. La catégorie 9 est affichée sous `motion_rate`.

### Mesures en entraînement sur 13.0.5

Si le serveur annonce `training_frames_v1`, une publication Live peut inclure
`"measure_v1":{"kind":81,"motion":59565922613,"bones":[24138570903]}`.
Le pilote envoie des messages `TrainingFrame` avec la génération active, la séquence,
l’identité du combattant et la frame brute du mouvement (0 pour F1).
Pendant la marche du combattant demandé, `walk` donne le stick horizontal, la vitesse et la position X de cette même frame, y compris si l’animation de marche change.
Sur le mouvement demandé, `parts` donne les triplets os, index et statut du groupe 0.
`attacks` indique les ID actifs de 0 à 7. Le contact ne permet pas de compter les frappes.

Pour changer de règles après la mesure de F3 de la génération 1, ajouter
`"after":{"generation":1,"frame":3}` à la mesure de la génération suivante.
La publication attend le bon mouvement hors arrêt. Vérifier la génération suivante
sur le même coup et écarter les séquences trouées ou les os ambigus.
La mesure précède la mise à jour des compteurs de récupération et de coup raté.
Une publication ordinaire ou la restauration après déconnexion arrête la mesure.
