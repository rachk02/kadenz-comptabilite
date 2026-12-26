# Documentation des traitements et chemin de révision

Ce document répond à l'article 22, 6°, de l'Acte uniforme relatif au droit comptable et à l'information financière : permettre de reconstituer le chemin de révision et donner accès à la documentation des analyses, de la programmation et des procédures des traitements. Il décrit le logiciel Kadenz Comptabilité tel qu'il est dans la branche principale au commit ecc1da7. Il ne vaut ni attestation de conformité ni avis d'un expert.

Texte cité : Acte uniforme publié au Journal officiel de l'OHADA du 15 février 2017, articles 19, 20, 22 et 24 (fichiers dans docs/sources).

## 1. Architecture des données

- Un dossier par entreprise, dans une base chiffrée (ChaCha20-Poly1305) dont la clé est protégée par le compte Windows du poste. Les mots de passe des utilisateurs sont conservés sous forme d'empreinte Argon2.
- Le format enregistré est décrit dans docs/spec-donnees.md. Ce document-là précède certaines fonctions (pièces jointes, modèles) et doit être mis à jour ; en cas d'écart, les migrations du code font foi (crates/stockage/src/migrations).
- Programmation : Rust. Règles comptables dans crates/domaine, enregistrement dans crates/stockage, import dans crates/import, états dans crates/etats, fichiers édités dans crates/editions, écrans dans crates/app.

## 2. Les traitements

### 2.1 Saisie et brouillard

Données de chaque pièce : journal, date de valeur, référence de la pièce, libellé, origine, auteur, lignes (compte, débit ou crédit). Le brouillard reste modifiable et supprimable. Contrôles à l'enregistrement et à la validation : au moins deux lignes et deux comptes, montants non nuls, débit égal au crédit, champs obligatoires présents, sans caractères invisibles, compte de détail ouvert.

### 2.2 Validation

La validation d'une pièce est une transaction : elle aboutit entièrement ou pas du tout. Elle attribue :

- un rang général, qui suit sans trou la suite des écritures du dossier ;
- un numéro, continu par journal et par exercice ;
- la date d'enregistrement : la date de valeur si sa période est ouverte, sinon le premier jour de la période ouverte suivante ;
- une empreinte SHA-256 calculée sur le contenu de l'écriture et l'empreinte précédente (forme « compta-ecriture-1 », crates/stockage/src/chaine.rs).

Les pièces jointes du brouillon suivent l'écriture et sont figées, chacune avec son empreinte.

Des verrous dans la base refusent la modification, la suppression ou le remplacement d'une écriture, d'une ligne, du journal d'audit et des pièces jointes validées. Une écriture ne peut s'insérer que dans une période ouverte, au rang et au numéro suivants, équilibrée.

### 2.3 Import de Kadenz

Fichier CSV exporté par Kadenz, lu strictement (UTF-8 avec marque d'ordre des octets, point-virgule, en-tête attendu). L'aperçu n'écrit rien. La confirmation enregistre et valide en une transaction les pièces nouvelles, et conserve le fichier source avec son empreinte SHA-256 comme pièce probante (article 22, dernier alinéa). Un même fichier est refusé ; une pièce déjà enregistrée est reconnue par sa date de valeur, sa référence et son libellé, les règlements étant comparés ligne à ligne.

### 2.4 Lettrage, relevés de banque, pointage

Ces traitements ne changent aucune écriture. Un lettrage, un pointage ou un relevé ne se supprime pas : il s'annule, et l'annulation reste datée. Un relevé est attaché à un compte de classe 5 ; son solde d'ouverture et ses mouvements donnent son solde de clôture.

### 2.5 Clôtures

- **Mois** : toujours le plus ancien mois ouvert, terminé, sans brouillard daté jusqu'à sa fin. La période close ne se rouvre pas.
- **Exercice** : contrôles listés à l'écran (exercices antérieurs, mois précédents, brouillards, exercice suivant, bilan d'ouverture égal au bilan de clôture précédent au sens de l'article 34, résultat antérieur affecté, intégrité des écritures). Puis, en une transaction : à-nouveaux au premier jour de l'exercice suivant (journal AN, référence « AN- » et le code de l'exercice, classe 9 exclue) et fermeture du dernier mois.
- Le résultat reste au compte 131 ou 139 jusqu'à une écriture d'affectation saisie par l'utilisateur.
- **Date du poste** : avant une clôture, le logiciel remonte les dates du journal d'audit jusqu'à la dernière confirmation, en ignorant connexions, mots de passe, sauvegardes et éditions. S'il trouve un trou de plus de 31 jours entre deux dates successives, la confirmation montre la dernière date sûre et la date qui suit le trou ; l'accord inscrit au journal d'audit tous les écarts, avec le mois ou l'exercice clos. Les enregistrements de brouillards comptent parmi ces dates. Limite acceptée : une date avancée par étapes de 31 jours au plus n'est pas signalée.

### 2.6 États et éditions

Les états sont calculés à partir des écritures validées. Les montants saisis à la main (certaines notes annexes, certains postes des flux de trésorerie) et les répartitions de comptes entre postes sont conservés comme réglages du dossier : **ils ne sont pas scellés comme les écritures**. Leur modification demande le droit de paramétrer et laisse au journal d'audit la valeur d'avant et d'après. La clôture de l'exercice ne les bloque pas : une édition « Définitive » des états peut être suivie d'une autre au contenu différent.

Chaque fichier édité (journal, grand-livre, balance en PDF, Excel ou CSV ; états financiers en PDF ou Excel) porte un numéro d'édition, la date, l'exercice, la période, la mention « Provisoire » ou « Définitive » (définitive quand tous les mois couverts sont clos) et l'empreinte SHA-256 de son contenu, identique d'un format à l'autre. L'édition est consignée au journal d'audit. Un dossier ouvert en lecture seule ne retient pas le numéro.

### 2.7 Système minimal de trésorerie

Les états du système minimal de trésorerie (bilan, compte de résultat, journal de trésorerie, notes) et la ventilation des écritures par rubrique sont programmés ; une ventilation est inscrite au journal d'audit et ne se modifie plus après la clôture de l'exercice. La création d'un dossier fixe le Système normal : aucune commande à l'écran ne permet d'ouvrir un dossier dans ce système. La correspondance entre comptes et lignes est un choix du logiciel, et le résultat reste non calculé tant que deux éléments de sa formule ne sont pas élucidés.

### 2.8 Correction en négatif

« Corriger », sur la fiche d'une écriture validée, passe en une transaction l'inscription en négatif (validée) et le brouillard de l'écriture exacte (article 20). Il demande le droit de valider, défait les lettrages et pointages de l'écriture et laisse au journal d'audit la trace de la correction. Refus : écriture déjà corrigée, correction d'une correction, à-nouveaux reportés par la clôture, exercice antérieur. Le brouillard exact peut être supprimé : l'écriture reste alors annulée sans remplaçante, ce que la confirmation annonce et la fiche affiche. Un rôle qui saisit sans valider peut aussi le modifier ou le supprimer. Une correction dans un mois de TVA déjà liquidé est permise avec un avertissement, sans recalcul ; une liquidation saisie à la main en cours de mois n'est pas reconnue.

### 2.9 Plan de comptes

Sous-comptes, mise en sommeil, réveil et suppression d'un sous-compte jamais utilisé, avec le droit de paramétrer ; chaque geste est au journal d'audit. Les comptes 131 et 139, un compte à relevé de banque et un compte mouvementé ne se subdivisent pas.

## 3. Article 22, point par point

| Point | Exigence (résumé) | Traitement | Limites à connaître |
| --- | --- | --- | --- |
| 1° | Origine, contenu et imputation à l'entrée ; restitution sur papier ou en clair | Champs obligatoires « Origine », « Libellé », comptes ; écrans et fichiers PDF, Excel, CSV | Aucune relevée |
| 2° | Irréversibilité ; validation de chaque donnée, au plus tard chaque mois | Validation, verrous, empreintes enchaînées | La validation au moins mensuelle n'est ni imposée ni rappelée comme telle. La correction en négatif de l'article 20 se fait par « Corriger » (section 2.8). Les saisies des états ne sont pas scellées (section 2.6) |
| 3° | Pas d'insertion intercalaire ; clôture informatique au moins trimestrielle, au plus tard à la fin du trimestre suivant | Rang et numéros continus, périodes closes, rappel de la date limite | Le rappel n'oblige à rien. Deux lectures du délai sont montrées, la plus proche est retenue |
| 4° | Ordre des dates de valeur ; opération d'une période close reportée au premier jour ouvert, avec sa date de valeur | Date d'enregistrement et date de valeur conservées ; journaux classés par date d'enregistrement, puis date de valeur, puis rang | Une opération reportée se classe au premier jour de la période ouverte, sa date de valeur étant indiquée à côté |
| 5° | Durabilité et conservation | Base chiffrée, écriture forcée sur le disque, sauvegardes chiffrées et vérifiées à la restauration | La conservation de dix ans (article 24) dépend de l'entreprise : le logiciel ne garde que les 10 dernières sauvegardes automatiques et n'archive pas à long terme |
| 6° | Chemin de révision et accès à la documentation | Présent document, sections 4 et 5 | Le journal d'audit se lit dans les Paramètres, par l'administrateur, sans export ; pas de commande pour lancer une vérification complète à la demande ; les fichiers joints ne s'ouvrent que depuis « Journaux » |
| 7° | États périodiques numérotés et datés | Numéro et date d'édition sur les fichiers édités | Les écrans ne sont pas numérotés ; la TVA et la balance âgée n'ont pas d'édition. Des états d'un exercice clos peuvent différer d'une édition à l'autre (section 2.6) |
| Dernier alinéa | Pièce justificative pour chaque enregistrement ; données d'un autre système appuyées d'une pièce probante | Référence de pièce obligatoire, fichiers joints ; fichier Kadenz conservé | Joindre un fichier n'est pas obligatoire. Le fichier importé ne se rouvre pas depuis l'écran |

## 4. Chemin de révision

### 4.1 Du document au poste d'un état

1. **Pièce** : la référence saisie, et le fichier joint.
2. **Écriture** : « Journaux », recherche par libellé, pièce, montant ou compte ; le détail donne la date d'enregistrement, la date de valeur, l'auteur de la validation et les pièces jointes.
3. **Grand-livre** : le compte et son solde après chaque ligne.
4. **Balance** : les cumuls et soldes du compte.
5. **État** : le poste du bilan, du compte de résultat ou des flux qui reprend le compte.

### 4.2 Du poste d'un état au document

Un montant choisi dans un état, dans la TVA ou au tableau de bord montre les comptes ou les écritures qui le composent. Ces écrans ne montrent pas les fichiers joints : relevez la référence de la pièce, puis recherchez-la dans « Journaux », dont le détail donne les « Pièces jointes » et « Ouvrir ».

### 4.3 Contrôle des fichiers édités

L'empreinte d'une édition porte sur tout son contenu, numéro et date d'édition compris : les trois formats d'une même édition ont la même, mais deux éditions des mêmes données ont des empreintes différentes. Le journal d'audit ne retient pas l'empreinte et aucune commande ne la recalcule à partir d'un fichier. Pour comparer dans le temps, conservez hors du poste une édition complète, puis rapprochez ses lignes et ses totaux d'une édition récente de la même période.

## 5. Journal d'audit et droits

Le journal d'audit est en ajout seul, lu à l'écran par l'administrateur seul (« Paramètres », « Journal d'audit » : filtres par utilisateur, action et dates, pages de 100 lignes, aucun export). Chaque ligne porte la date et l'heure du poste, l'identifiant de l'utilisateur, l'objet, l'action, et selon le cas l'état avant et après. Sont consignés : connexions et comptes utilisateurs, dossier et paramètres, journaux, fiches des tiers, brouillons et validations, pièces jointes, imports, modèles, lettrages, relevés et pointages, clôtures et exercices, éditions, sauvegardes et restaurations (avec le compte Windows), confirmation de la date du poste.

| Rôle | Droits |
| --- | --- |
| Administrateur | consulter, saisir, valider, clôturer, paramétrer, exporter, sauvegarder, gérer les utilisateurs, consulter le journal d'audit ; seul à restaurer depuis un dossier ouvert |
| Comptable | les mêmes, sauf gérer les utilisateurs, consulter le journal d'audit et restaurer |
| Saisie | consulter, saisir |
| Consultation | consulter, exporter |

Sans connexion, la restauration n'est possible que si le dossier est absent ou illisible ; elle demande le mot de passe des sauvegardes.

## 6. Contrôles d'intégrité

| Contrôle | Quand | Ce qui est vérifié |
| --- | --- | --- |
| Restauration d'une sauvegarde | avant de remplacer le dossier | structure de la base et ses verrous, empreintes enchaînées des écritures, pièces jointes |
| Clôture d'exercice et report des à-nouveaux | contrôle « La chaîne des écritures est intacte » | empreintes enchaînées des écritures |
| Vérification complète | **aucune commande à l'écran** | en plus : recoupement avec le journal d'audit et fichiers importés conservés |

La vérification complète existe dans le code et dans les essais automatiques ; l'application ne la lance pas.

## 7. Limites générales

- Qui détient la clé du dossier et maîtrise la base peut retirer les verrous et réécrire les données. Une réécriture complète, avec empreintes et journal d'audit recalculés, ne serait pas détectée de l'intérieur. Seule une comparaison avec des éléments conservés hors du poste, par exemple des éditions imprimées, la révèle.

- La date est celle du poste.
- L'extourne existe dans le code, sans commande à l'écran. La proposition d'affectation du résultat n'est offerte qu'à une entreprise individuelle (« Mettre l'affectation au brouillard »).
- Le plan de comptes et les états sont à confirmer par un comptable.

## 8. Tester les traitements

L'article 22, 6°, vise les tests nécessaires au contrôle. Les essais automatiques sont dans le dépôt (dossiers tests et essais de chaque composant) et se lancent par la commande cargo test. Un contrôleur peut aussi travailler sur un dossier d'essai aux données fictives ; les captures et valeurs prévues sont dans docs/plan-manuel.md.
