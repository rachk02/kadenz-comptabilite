# Données et stockage (jalon J3)

Ce document fige ce que `compta-stockage` écrit sur le disque. Les articles cités sont ceux de l'Acte uniforme relatif au droit comptable et à l'information financière. Les choix marqués **proposition** sont à confirmer.

## 1. Fichiers sur le disque

Le stockage reçoit un dossier racine de l'application ; il n'en choisit aucun lui-même.

```
<racine>/
  dossiers/
    <identifiant>/              16 chiffres hexadécimaux tirés au hasard
      compta.sqlite             base chiffrée d'une entreprise
      compta.cle                clé de la base, protégée par Windows (compte courant)
      sauvegarde.reglage        dossier des sauvegardes et mot de passe protégé
```

- Une base par entreprise. Les utilisateurs, le plan, le journal d'audit sont dans la base de l'entreprise.
- Moteur : SQLite3 Multiple Ciphers, ChaCha20-Poly1305 (`vendor/libsqlite3-sys`, repris de Kadenz). Journal WAL, `synchronous=FULL` (une validation confirmée survit à une coupure de courant), `foreign_keys=ON`.
- Un dossier en cours de création est écrit sous `<identifiant>.nouveau` et renommé à la fin : une création interrompue ne laisse pas de demi-dossier listé.

## 2. Tables

Toutes les tables sont `STRICT`. Les montants sont des `INTEGER` en unités de la monnaie. Les dates sont des textes `AAAA-MM-JJ`.

| Table | Contenu |
| --- | --- |
| `dossier` | Une seule ligne : identifiant, raison sociale, forme, adresse, numéros d'immatriculation et fiscal, pays, monnaie, système |
| `utilisateur` | Nom, identifiant, mot de passe haché (Argon2), rôle, actif |
| `parametre` | Clé et valeur JSON |
| `exercice` | Code, début, fin |
| `periode` | Une ligne par mois d'exercice : début, fin, date et auteur de la clôture |
| `compte` | Plan officiel copié à la création (verrouillé) et subdivisions de l'entreprise |
| `journal` | Code, libellé |
| `brouillon` | Écritures en cours, contenu JSON du `Brouillard` du domaine |
| `ecriture` | Écritures validées seulement : rang, exercice, journal, numéro, mentions, totaux, nombre de lignes, empreinte |
| `ligne` | Lignes des écritures validées |
| `chaine` | Une seule ligne : rang et empreinte du dernier maillon (la tête, gardée à part) |
| `audit` | Qui, quand, quoi, avant et après ; ajout seul |

Les tables `piece_jointe`, `modele_ecriture`, `modele_ligne`, `edition`, `cloture` et `droit_role`, prévues à l'origine, n'existent pas à ce jour.

La migration 0002 ajoute `import_lot` (un fichier importé par ligne : empreinte SHA-256 unique, nom, contenu, date, auteur, premier rang et nombre d'écritures ; ajout seul) et l'index `ecriture_piece` sur la référence de pièce et la date de valeur.

La migration 0003 ajoute le lettrage et le rapprochement bancaire, dans des tables à part : aucune écriture ni ligne validée n'est touchée. Rien ne s'y supprime.

| Table | Contenu et règles |
| --- | --- |
| `lettrage`, `lettrage_ligne` | Lettrage d'un compte 40 ou 41. Une ligne d'écriture n'a qu'un lettrage actif. Un lettrage ne fait que s'annuler, une fois, ce qui libère ses lignes |
| `releve`, `releve_ligne` | Relevé d'un compte de classe 5 : fichier gardé, empreinte, période, soldes d'ouverture et de clôture. Un même fichier (empreinte sans les fins de ligne) ne s'importe qu'une fois tant qu'il n'est pas annulé, et un fichier réenregistré aux mêmes soldes et aux mêmes lignes est refusé aussi ; seul le dernier relevé du compte, non pointé, s'annule ; ses lignes ne se modifient pas |
| `pointage`, `pointage_element` | Pointage entre les lignes des livres et celles du relevé d'un même compte. Un élément n'a qu'un pointage actif. Un pointage ne fait que s'annuler |

La migration 0004 ajoute les fiches de tiers, sans toucher aux écritures.

| Table | Contenu et règles |
| --- | --- |
| `tiers` | Nom, type (client, fournisseur ou les deux), adresse, téléphone, localisation, IFU, RCCM, régime d'imposition, actif. Une fiche se désactive et ne se supprime pas |
| `tiers_compte` | Comptes 40 et 41 rattachés ; un compte appartient à une fiche au plus |

Clés de la table `parametre`. Chaque modification est tracée dans l'audit.

| Clé | Valeur | Absente | Droit pour écrire |
| --- | --- | --- | --- |
| `edition_numero` | Numéro de la dernière édition produite | 0 | Consulter |
| `tva.taux` | Liste des taux de TVA saisis | Aucun taux | Paramétrer |
| `tva.journaux_de_liquidation` | Liste des codes des journaux dont les écritures liquident la TVA | Aucun journal | Paramétrer |
| `releve_lecture_<compte>` | Lecture du relevé retenue pour ce compte de banque | Lecture devinée à l'import | Saisir |

**Deux états.** La première intention était une table d'écritures avec un état. Ici les brouillards sont dans leur propre table : `ecriture` et `ligne` ne contiennent que du validé, leurs interdictions sont sans condition et la balance n'a pas d'état à filtrer.

## 3. Validation

Une validation est une seule transaction `BEGIN IMMEDIATE` :

1. droit du compte relu en base, calendrier relu en base ;
2. registre de la chaîne comparé à la tête conservée, relu s'il diffère ;
3. contrôle du domaine (`Brouillard::controler` ou `EcritureValidee::correction`) ;
4. comptes : existants, ouverts et de détail (sauf pour une correction, qui reprend à l'identique les comptes corrigés, même fermés ou subdivisés depuis) ; journal existant ;
5. `Registre::valider` : numéro, rang, empreinte ;
6. lignes, puis en-tête, puis audit, puis suppression du brouillard.

Si quoi que ce soit échoue après l'étape 5, le registre en mémoire est jeté et sera relu. L'auteur d'une écriture est l'identifiant du compte connecté, jamais un texte fourni par l'appelant.

**L'en-tête est le sceau.** Les lignes s'insèrent d'abord (clé étrangère différée vers `ecriture`) ; l'insertion de l'en-tête vérifie par déclencheur : rang suivant la tête, numéro suivant dans le journal et l'exercice, au moins deux lignes et deux comptes, nombre de lignes et totaux exacts, débit égal au crédit, période ouverte. Une fois l'en-tête posé, plus aucune ligne ne peut s'ajouter. Des lignes sans en-tête font échouer la transaction tant que les clés étrangères sont actives ; une connexion directe qui les coupe peut en écrire : elles n'entrent dans aucun solde (toute lecture joint l'en-tête), la vérification du dossier les signale, et elles bloquent la validation du rang qu'elles occupent.

**Lots.** Des saisies (import) se valident en une transaction, toutes ou aucune. Des brouillards choisis se valident en une transaction où un brouillard refusé reste en place avec sa raison, sans arrêter les autres.

## 4. Irréversibilité

Les tables protégées n'ont pas de rowid caché. Une écriture ne s'insère que sur une connexion du logiciel (fonction `compta_service`) : un autre outil ne peut pas en forger une qui bloquerait la chaîne. Qui possède la clé et recrée cette fonction le peut encore. L'audit se numérote sans trou.

Des déclencheurs SQL refusent :

- tout `UPDATE`, `DELETE` ou remplacement (`INSERT OR REPLACE`) sur `ecriture`, `ligne` et `audit` ;
- tout recul de la tête de chaîne, sa suppression, une seconde tête ;
- la modification des dates d'une période, sa suppression, sa réouverture, la clôture hors de l'ordre ou datée d'avant sa fin (le jour présent, lui, est contrôlé par le service) ;
- une période ou un exercice qui en chevauche un autre, une période hors de son exercice ;
- la modification ou la suppression d'un exercice ;
- la modification ou la suppression d'un compte officiel (sauf sa fermeture), la suppression ou le renumérotage d'un compte mouvementé ;
- la suppression ou le changement de code d'un journal mouvementé.

**Limite.** Qui possède la clé peut supprimer un déclencheur puis modifier la base. SQL ne peut pas l'empêcher. La commande « Vérifier le dossier » le voit : elle compare les déclencheurs au schéma attendu, refait la chaîne SHA-256, la compare à la tête conservée, puis vérifie que chaque validation citée par l'audit se retrouve dans la chaîne. Elle recalcule enfin l'empreinte de chaque fichier importé et vérifie que chaque import cité par l'audit est toujours là. Une falsification qui recalculerait toute la chaîne et la tête, puis recréerait les déclencheurs, resterait invisible : seule une empreinte notée hors de la base (édition imprimée) la révèle.

## 5. Comptes du plan

- Le plan officiel (`compta-plan`) est copié dans chaque dossier à sa création.
- Un compte est **de détail** s'il n'a aucun compte dont le numéro commence par le sien.
- Une subdivision prolonge le numéro d'un compte existant.
- **Proposition :** subdiviser un compte déjà mouvementé est refusé (ses écritures resteraient sur un compte qui n'est plus de détail).

## 6. Périodes et exercices

- Créer un exercice passe par `Calendrier::nouveau` (contiguïté, article 7) puis écrit ses périodes mensuelles.
- Le calendrier présenté au domaine est toujours reconstruit des tables, avec les périodes closes.
- Clore : la plus ancienne période ouverte, seulement si sa fin est passée à l'horloge du poste (la date donnée par l'appelant ne peut que la retarder) et si aucun brouillard n'a de date de valeur antérieure ou égale à cette fin.
- La clôture mensuelle ne ferme jamais le dernier mois d'un exercice : il se ferme par la clôture d'exercice, geste distinct fait après les écritures d'inventaire, les autres mois étant clos.
- La clôture d'exercice est une seule transaction : contrôles, à-nouveaux au premier jour de l'exercice suivant (journal `AN`, pièce `AN-<code>`), fermeture du dernier mois. Le résultat reste au compte 131 ou 139 : son affectation se saisit. Un exercice clos sans à-nouveaux se reporte ensuite, une seule fois.
- Balance générale : les écritures des journaux d'à-nouveaux font le solde d'ouverture et comptent selon leur date de valeur, même enregistrées après la date demandée ; les autres comptent selon leur date d'enregistrement.

## 6 bis. Import du journal de Kadenz

- Une seule transaction : écritures, fichier gardé comme pièce probante avec son empreinte, audit. L'empreinte figure dans l'origine de chaque écriture, donc dans la chaîne.
- Un fichier dont le nom porte « -provisoire » est refusé, copie renommée comprise.
- Retours à la ligne et tabulations d'un libellé deviennent une espace ; le trait d'union conditionnel est retiré.
- La nature d'une pièce (règlement, sinon facture ou avoir) se lit au début de son libellé, pas au code du journal, réglable dans Kadenz et mis en correspondance ici.
- Une pièce se reconnaît à sa date de valeur, sa référence et son libellé, hors lignes de correction. Une facture ou un avoir déjà là est ignoré ; les règlements se comparent ligne à ligne (sens et montant), occurrences comptées. L'aperçu montre ce qui est ignoré.
- Une facture ou un avoir neuf qui répète une ligne dans le fichier est signalé : l'import attend que l'utilisateur confirme cette pièce, une par une.
- Le même fichier, octet pour octet, ou un fichier sans rien de neuf, est refusé.
- Les correspondances de comptes et de journaux choisies restent d'un fichier à l'autre tant que le dossier reste ouvert ; elles ne sont pas écrites dans la base. La confirmation d'import dit celles qui s'appliquent.

## 7. Rôles et droits (proposition)

| Droit | Administrateur | Comptable | Saisie | Consultation |
| --- | --- | --- | --- | --- |
| Consulter | oui | oui | oui | oui |
| Saisir un brouillard | oui | oui | oui | non |
| Valider et corriger | oui | oui | non | non |
| Clôturer | oui | oui | non | non |
| Paramétrer (fiche, exercices, comptes, journaux) | oui | oui | non | non |
| Exporter | oui | oui | non | oui |
| Sauvegarder | oui | oui | non | non |
| Gérer les utilisateurs | oui | non | non | non |

La matrice est fixe dans le code. Une session ne vaut que dans le dossier où elle a été ouverte ; les identifiants se comparent sans casse, lettres accentuées comprises. Toute écriture comptable ou de paramétrage passe par un point unique qui relit le rôle en base et appelle `acces_ecriture()`, qui répond oui (décision 14). Restent en dehors : la trace de connexion, le réglage et la trace des sauvegardes (on doit pouvoir sauvegarder en lecture seule) et la restauration.

L'auteur d'une écriture est le compte qui la valide ; qui a saisi le brouillon reste dans le journal d'audit. Un dossier garde au moins un administrateur actif.

Le droit « Exporter » est relu en base à chaque export des livres et des états, et pour noter une édition ; sans lui, le bouton « Exporter » est absent. La TVA, le lettrage, la banque et l'import ne produisent aucun fichier à ce jour. Ouvrir une pièce jointe relève de « Consulter ».

Le droit « Saisir un brouillard » couvre aussi le lettrage, l'import et l'annulation d'un relevé, le pointage et les fiches de tiers. La clôture d'exercice et le report des à-nouveaux demandent le droit « Clôturer ».

## 8. Sauvegarde et restauration

- Copie par l'API de sauvegarde en ligne, rechiffrée par le mot de passe de sauvegarde (8 caractères au moins), en journal `DELETE`.
- Chaque entreprise a son propre dossier de sauvegarde. Nom : `compta-<identifiant>-<genre>-AAAAMMJJ-HHMMSS.kcs`. La rotation (10 automatiques) ne touche que les fichiers de cet identifiant et garde toujours celle qui vient d'être faite. Un réglage abîmé est une erreur dite. Les sauvegardes ne se rangent pas sous les données (chemins comparés sous leur forme réelle, sans casse) ; un partage réseau est accepté.
- Restauration : la sauvegarde est recopiée à part, puis migrée et vérifiée (intégrité, clés étrangères, déclencheurs, chaîne et tête) **avant** tout échange. Le WAL de la base courante est replié, puis elle est renommée `.avant-restauration-<horodatage>`, jamais supprimée ; un WAL ou SHM restant prend ce nom suivi de `-wal` ou `-shm`. L'audit note le compte Windows et le nombre d'écritures retirées. Une sauvegarde d'un autre dossier est refusée.
- Restaurer depuis un dossier ouvert est réservé à l'administrateur, dont le rôle est relu en base. Sans connexion, la restauration ne sert que si le dossier est absent ou illisible sur le poste : un dossier lisible ne s'écrase pas.
- Ordre des automatiques : `sauvegarde.ordre`, à côté de `sauvegarde.reglage`, nomme une sauvegarde automatique par ligne dans l'ordre où elle a été faite ; la date du poste peut avoir été fausse. La rotation suit cet ordre. Une sauvegarde absente de la liste (autre poste partageant le dossier) n'est retirée que si elle est datée d'avant toutes celles de la liste. Un fichier abîmé est réécrit ; s'il ne se lit ou ne s'écrit pas, rien n'est retiré.
- Témoin d'échange : pendant l'échange d'une restauration, `compta.sqlite.echange` contient le suffixe `.avant-restauration-<horodatage>` de la mise de côté. Après une coupure, si la base manque et que la base préparée `compta.sqlite.restauration` est encore là, la mise de côté nommée reprend sa place avec son journal et sa clé, avant toute lecture de la clé. Aucun fichier présent n'est écrasé ; une clé neuve écartée est gardée en `compta.cle.abandonnee<suffixe>`. Sans témoin, rien ne bouge.

## 9. Migrations

SQL embarqué, rang égal à `PRAGMA user_version`, une transaction par migration, refus d'un schéma plus récent. Une migration publiée ne change plus. À partir de la migration 0002, chaque migration a un essai qui part d'un schéma de la version précédente, rempli par les migrations antérieures (aucune base n'entre dans le dépôt).

## 10. Lectures et tâches longues

- Journal et grand-livre : lignes servies par tranches (`sauter`, `limite`) avec le total. Filtre par exercice, journal, début de compte, dates d'enregistrement et texte (libellé, pièce, compte et, pour une suite de chiffres, montant), sans tenir compte de la casse ni des accents.
- Balance : recalculée à chaque lecture, jamais stockée.
- Validation, vérification, sauvegarde et restauration reçoivent un `Suivi` : avancement et annulation. Une tâche annulée n'écrit rien.
- Journal, grand-livre, balance et contrôle de la base s'arrêtent par `Dossier::interrupteur()`, depuis un autre fil.
