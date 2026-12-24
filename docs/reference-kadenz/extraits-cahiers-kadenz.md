# Extraits des cahiers de Kadenz sur la comptabilité

Copie de référence, figée : passages repris mot pour mot des documents du dépôt Kadenz, commit 99fc130 du 2026-12-24. Ils servent de contexte ; les décisions qu'ils contiennent restent à confirmer pour ce logiciel (voir le cahier des charges, section 2). Ne pas modifier ici.

## docs/cahier-phase2.md, section 2 : décisions de l'utilisateur (2026-11-12)

3. **Suite** : la comptabilité est le produit qui suit la gestion commerciale.

64. **Valorisation du stock** (recommandation de kadenz-34, retenue par l'utilisateur le 2026-11-16) : coût moyen pondéré, recalculé à chaque entrée. Conformité au SYSCOHADA à vérifier avec 3.2.

68. **Avant la 1.0.0** (reçue par kadenz-8e le 2026-11-16 : « ok on finit tout avant de publier ») : d'abord les chantiers métier de l'étape 2 (stock 3.3, export SYSCOHADA 3.2), puis le vrai certificat de signature, puis une installation réelle sur une machine, puis la publication de la 1.0.0 avec l'accord explicite de l'utilisateur. Aucune release avant.

## docs/cahier-phase2.md, section 3.2 : export comptable SYSCOHADA

- Recouvre, selon la section 17 du cahier V1 : journal des ventes et état de la TVA collectée.
- Touche : factures, avoirs et règlements validés (déjà figés à la validation), paramètres de TVA.
- Lien avec la décision 3 : la comptabilité devenant le produit suivant, l'export doit être pensé comme la première brique de ce produit (mêmes écritures, même plan de comptes), pas comme un fichier isolé.
- À savoir avant de spécifier : le plan de comptes à utiliser (comptes de ventes, de TVA, de clients), le format attendu, le traitement des avoirs et des retenues. Ces règles doivent venir d'une source vérifiée (texte de référence ou comptable), pas de ce brouillon.

## docs/cahier-phase2.md, questions ouvertes

3. **SYSCOHADA** : quel format de sortie, pour quel logiciel comptable en attendant la comptabilité Kadenz, et quelle source fait foi pour le plan de comptes (comptable, texte de référence) ?

## docs/jalons-phase2.md

Version 0.22 du 2026-11-16 : Export SYSCOHADA (étape 2, chantier 3.2) : jalons C1 (b7990d7), C2 (09bc692, 2187721) et C3 faits ; essai C3 à l'écran conforme le 2026-11-16 sur un banc neuf, détail dans docs/spec-export-syscohada.md 0.5. Les questions de sa section 7 (logiciel comptable cible, qui confirme les comptes, pièce d'un règlement) restent à l'utilisateur.

Socle commun de la suite (4.3) :

- Proposé par kadenz-34 : pas de jalon à part. Le stockage de la V1 sépare déjà le socle (entreprise, comptes, droits, tiers, produits, paramètres, licence, audit : entreprise.rs, comptes.rs, droits.rs, tiers.rs, produits.rs, parametres.rs, licence.rs, audit.rs) de la gestion commerciale (documents, règlements, relances, tableau de bord, impression). F1 écrit cette frontière dans le protocole : les opérations du socle et celles de la gestion commerciale sont des familles distinctes, et la comptabilité ajoutera la sienne sans toucher aux autres.
- Le déplacement du socle dans un crate à part (kadenz-socle) attend le début de la comptabilité. Le faire avant, sans second produit pour le valider, risquerait de tracer la frontière au mauvais endroit.

## docs/cahier-des-charges.md (V1) : fiche entreprise

Une seule fiche par installation, saisie via un assistant de premier lancement : nom, adresse, téléphone, email, site web, localisation, régime d'imposition, RCCM, IFU, jusqu'à 2 comptes bancaires, logo, nom des responsables (facturation, comptabilité). Aucune donnée d'entreprise n'est livrée dans le code ou dans le dépôt.

Table Entreprise : Id, Nom, Adresse, Telephone, Email, SiteWeb, Localisation, RegimeImposition, RCCM, IFU, Banque1, Banque2, Logo, Logo2, ResponsableFacturation, ResponsableComptabilite. Une seule ligne (contrainte Id = 1).

Rôles sur le poste : Admin, Comptable, Commercial, Consultation.

## CHANGELOG.md

Version 1.0.0 du 2026-11-17 :

- Export comptable SYSCOHADA (jalons C1 à C3) : paramètres comptables, écritures des ventes et des encaissements, TVA collectée, clôture d'un mois ; rubrique Comptabilité (journal, TVA collectée), export CSV et Excel.

Version 0.3.2 du 2026-11-26, corrigé :

- Comptabilité : le journal s'affiche dès l'ouverture de la page, sur le mois précédent, sans rechoisir le mois.
