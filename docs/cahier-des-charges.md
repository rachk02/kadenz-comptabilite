# Kadenz Comptabilité, cahier des charges

| Version | Date | Changement |
| --- | --- | --- |
| 0.1 | 2026-12-24 | Premier jet : décisions connues, héritage de Kadenz à confirmer, périmètre proposé article par article, questions pour l’utilisateur. Rien n’est codé. |
| 0.2 | 2026-12-24 | Section 7 : décisions de la version 1, décidées par délégation, révisables. Socle du code monté. |

Statut : **proposé**. Seule la section 1 est décidée. Le reste est une proposition, révisable par l'utilisateur, et toute règle comptable renvoie à `sources-officielles.md`.

## 1. Décidé

- **2026-11-12** (décision 3 du cahier de la phase 2 de Kadenz) : la comptabilité est le produit qui suit la gestion commerciale.
- **2026-11-25** : la comptabilité est un **logiciel à part**, séparé de Kadenz, avec sa propre application, sa licence et ses versions. Cette consigne remplace l'idée de modules de Kadenz activés par clé de licence, et prime sur la section 4.3 du cahier de la phase 2 (« licence et modules » partagés), écrite avant.
- **2026-12-24** : dépôt privé `rachk02/kadenz-comptabilite`, dossier `C:\Users\rachk\ZedProjects\kadenz-comptabilite`.

## 2. Hérité de Kadenz, à confirmer pour ce produit

Ces décisions ont été prises pour Kadenz (cahier de la phase 2, section 2). Elles ne valent pas ici tant que l'utilisateur ne les a pas reprises.

| Kadenz | Décision | Pour la comptabilité |
| --- | --- | --- |
| 4 et 21 | Abonnement mensuel ou annuel, compté par entreprise, postes inclus et postes en plus | à confirmer |
| 5 | Travail hors connexion, puis resynchronisation | à confirmer ; l'article 22 (validation et clôture) demande un serveur de référence |
| 6 et 20 | Lecture seule à l'échéance, consultation, impression et export toujours permis | à confirmer ; l'article 24 impose de garder les livres dix ans |
| 16 et 28 | Serveur chez l'entreprise, base chiffrée, accès à distance par un relais aveugle | à confirmer |
| 22 | Zones : UEMOA, CEMAC et autres pays OHADA (Guinée, Comores, RD Congo) | à confirmer ; monnaie et langue suivent le pays (article 17) |
| 23 | Entreprises de 5 à 20 postes | à confirmer |
| 29 | Licences signées par une clé du portail, émetteur dans chaque licence | à confirmer |

Peuvent rester communs avec Kadenz, si l'utilisateur le confirme : le portail des licences, le relais d'accès à distance, la charte graphique et les conventions de travail.

## 3. Point de départ dans Kadenz

- **Export SYSCOHADA** (spécification version 0.5, statut proposé, comptes à confirmer par un comptable) : journal des ventes (code VT) et des encaissements (code EN), état de la TVA collectée, clôture mensuelle avec empreinte SHA-256 contrôlée par le serveur, comptes paramétrables, nature comptable marchandise ou service sur chaque produit, CSV et Excel. Copie dans `reference-kadenz/spec-export-syscohada.md`.
- **Écrans** : page Comptabilité et rubrique Comptabilité des Paramètres, décrites par le chapitre 09 du manuel, copié dans `reference-kadenz/manuel-09-comptabilite.md` avec ses captures.
- **Code** : la ventilation par nature comptable (`crates/domaine/src/comptabilite.rs` de Kadenz), copiée pour référence dans `reference-kadenz/code/comptabilite.rs`.
- **Données utiles de Kadenz** : fiche entreprise (régime d'imposition, RCCM, IFU, banques, responsable de la comptabilité), tiers clients et fournisseurs sans compte comptable, factures et avoirs figés à la validation, règlements avec leur mode. Pas de facture fournisseur : les achats ne donnent pas encore d'écriture.
- **Lien proposé** : Kadenz fournit les écritures de ventes et d'encaissements à la comptabilité. Chaque import est appuyé d'une pièce probante (article 22, dernier alinéa). Le moyen (fichier CSV déjà produit, ou lien entre serveurs) reste à décider.

## 4. Périmètre proposé

Chaque bloc est une proposition. L'article cité est la source de l'exigence ; ce qui n'a pas de source le dit.

| Bloc | Contenu proposé | Source |
| --- | --- | --- |
| P1 Dossier et exercice | Un dossier par entreprise ; exercice civil, premier exercice de durée libre ; plan de comptes SYSCOHADA livré, subdivisions ajoutées par l'entreprise ; monnaie et langue du pays | articles 7, 17 (1° et 7°), 18 |
| P2 Saisie | Écritures en partie double, refus d'un déséquilibre ; date de valeur, pièce justificative référencée, origine et imputation ; journaux auxiliaires (ventes, achats, banque, caisse, opérations diverses) centralisés chaque mois | articles 16, 17 (2° à 5°), 19, 22 (1°) |
| P3 Validation et clôtures | Validation irréversible par période d'un mois au plus ; clôture informatique au moins trimestrielle ; opération tardive enregistrée au premier jour de la période ouverte avec sa date de valeur ; correction par inscription en négatif, jamais de modification | articles 20, 22 (2° à 4°) |
| P4 Livres | Livre-journal, grand-livre, balance générale, livre d'inventaire ; éditions numérotées et datées, restituables sur papier | articles 19, 22 (1° et 7°), 67 |
| P5 États financiers | Système normal : Bilan, Compte de résultat, Tableau des flux de trésorerie, Notes annexes, avec la colonne de l'exercice précédent ; Système minimal de trésorerie si retenu ; modèles de l'annexe à transcrire | articles 8, 11, 13, 21, 26, 28, 34 |
| P6 Fin d'exercice | Inventaire, livre d'inventaire, à-nouveaux égaux au bilan de clôture, report à nouveau pour une erreur d'un exercice antérieur | articles 16, 19, 20, 34 |
| P7 Contrôle et conservation | Journal d'audit et chemin de révision, documentation des traitements, conservation et lecture sur dix ans, sauvegardes | articles 22 (5° et 6°), 24 |
| P8 Import depuis Kadenz | Journaux VT et EN, avec pièce probante et contrôle d'équilibre | article 22, dernier alinéa |
| P9 Lettrage et rapprochement | Lettrage des comptes clients et fournisseurs, rapprochement bancaire | aucune source : usage courant des logiciels comptables, à confirmer par un comptable |
| P10 Déclarations fiscales | TVA et autres déclarations | dépend du pays : aucune source tant qu'il n'est pas choisi |

Hors périmètre proposé : comptes consolidés et combinés, normes IFRS (article 8), entités non soumises au SYSCOHADA (article 5), paie et GRH (logiciels séparés de la suite).

## 5. Questions pour l'utilisateur

1. **Première version** : quels blocs de la section 4 (P1 à P10) en font partie ?
2. **Premier pays visé** : il fixe la monnaie, la langue, la TVA et les déclarations.
3. **Système** : Système normal, Système minimal de trésorerie, ou les deux ?
4. **Technique** : langage et interface. Kadenz est en Rust avec Slint ; reprendre ses bibliothèques (domaine, stockage, licence, export) ou partir à neuf ?
5. **Nom commercial et licence** du logiciel.
6. **Comptable référent** qui confirme le plan de comptes et les écritures types.
7. **Lien avec Kadenz** : fichier exporté, ou lien direct entre les deux serveurs ?
8. **Héritage de la section 2** : quelles décisions de Kadenz valent aussi ici ?
9. **Questions restées ouvertes dans la spécification de l'export** (section 7) : avoirs au compte de ventes ou au 7019 / 7069 ; exigibilité de la TVA ; numéros des documents annulés ; pièce d'un règlement. La réouverture d'un mois clos (question 6) semble exclue par l'article 22 (irréversibilité) : à confirmer par un comptable.

## 6. Ressources

| Ressource | Où |
| --- | --- |
| Textes officiels, articles relevés, comptes connus, ce qui reste à réunir | `sources-officielles.md` |
| Acte uniforme et SYSCOHADA révisé en PDF | `sources/` |
| Spécification de l'export SYSCOHADA de Kadenz | `reference-kadenz/spec-export-syscohada.md` |
| Chapitre Comptabilité du manuel de Kadenz, avec ses captures | `reference-kadenz/manuel-09-comptabilite.md` |
| Extraits des cahiers de Kadenz sur la comptabilité | `reference-kadenz/extraits-cahiers-kadenz.md` |
| Code de la ventilation par nature | `reference-kadenz/code/comptabilite.rs` |
| Code du stockage comptable, ses tests et la migration des tables | `reference-kadenz/code/stockage/`, `reference-kadenz/code/migrations/` |
| Code de la rubrique Comptabilité (logique et écran Slint) | `reference-kadenz/code/app/` |
| Cahier de la phase 2 de Kadenz (décisions, socle commun, zones) | dépôt Kadenz, `docs/cahier-phase2.md` |
| Cahier des charges de Kadenz (entreprise, tiers, documents, droits) | dépôt Kadenz, `docs/cahier-des-charges.md` |
| Synchronisation, relais, licences et portail | dépôt Kadenz, `docs/spec-synchronisation.md`, `docs/spec-relais-websocket.md`, `docs/spec-codes-licence.md`, `docs/spec-portail.md` |
| Charte graphique et identité | dépôt Kadenz, `docs/marque/` |
| Procédures et pièges des autres projets | skill `socle` de l'utilisateur |

## 7. Décisions de la version 1

Décidées le 2026-12-24 par délégation, **révisables** par l’utilisateur ; (U) marque ses propres consignes. Elles répondent aux questions de la section 5.

| N° | Sujet | Décision |
| --- | --- | --- |
| 1 (U) | Produit | Logiciel à part : sa propre application, son dépôt, ses versions. Aucun lien de compilation avec le dépôt Kadenz. |
| 2 (U) | Design | **Celui de Kadenz 0.5.0**, à l’identique : menu à gauche, cadre et grain, cartes, police, icônes, boutons, confirmations, transitions, thème clair et sombre, couleurs au choix. Un utilisateur de Kadenz ne doit rien réapprendre. |
| 3 | Pays | Burkina Faso en premier. Français, franc CFA (XOF) en montants entiers. Le pays et la monnaie sont des données du dossier, jamais des constantes éparpillées. |
| 4 | Système comptable | Système normal d’abord. Le Système minimal de trésorerie vient ensuite (jalon J12), mais le modèle de données le prévoit : `systeme` est un champ du dossier. |
| 5 | Technique | Rust édition 2024, Slint, SQLite chiffrée : mêmes versions que Kadenz 0.5.0 (`Cargo.toml` de Kadenz). |
| 6 | Réemploi | Le code utile de Kadenz est **copié** puis adapté dans des crates `compta-*`. Chaque copie est inscrite dans `docs/origine-kadenz.md` (fichier d’origine, commit, ce qui a changé). |
| 7 | Mode | Un seul poste en version 1. Le stockage passe par une couche de service, pour ajouter un serveur plus tard sans réécrire les écrans. |
| 8 | Dossiers | Plusieurs entreprises (dossiers) sur un poste, une base chiffrée par dossier. Un cabinet comptable doit pouvoir s’en servir. |
| 9 | Exercice | Année civile par défaut, premier exercice de durée libre (article 7). |
| 10 | Correction | Aucune écriture validée ne se modifie ni ne se supprime. Correction par inscription en négatif, puis écriture exacte (article 20). |
| 11 | Lien avec Kadenz | Par le fichier CSV que Kadenz exporte déjà (journaux VT et EN). Pas de lien direct entre bases ou serveurs en version 1. |
| 12 | Fiscalité | La version 1 produit un **état préparatoire de TVA** (collectée, déductible, solde) à partir des comptes 443, 445 et 444. Aucun formulaire officiel, aucune échéance ni règle d’exigibilité tant qu’une source burkinabè officielle n’est pas au dossier. Les taux sont paramétrables, aucun n’est écrit dans le code. |
| 13 | Nom | « Kadenz Comptabilité », provisoire. Le nom affiché vient d’une seule constante. |
| 14 | Licence du produit | Reportée. L’application fonctionne sans licence pendant la construction ; prévoir seulement un point d’entrée unique (`acces_ecriture()`), qui répond toujours oui. |
| 15 | Langues | Français seul en version 1, mais tous les textes d’interface passent par `@tr` et les messages par le même système que Kadenz. |
| 16 | Confirmation comptable | Tant qu’un comptable n’a pas relu, l’écran À propos et les états portent la mention « Plan de comptes et états à confirmer par votre comptable ». Une seule constante la commande. |
