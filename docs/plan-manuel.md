# Plan du manuel et de la documentation des traitements (jalon J14)

État du logiciel décrit : branche main, commit ecc1da7.

## 1. Livrables

| Document | Public | Contenu |
| --- | --- | --- |
| manuel-utilisateur.md | Personne qui tient la comptabilité | Gestes, écran par écran, avec les libellés exacts |
| documentation-traitements.md | Contrôleur, comptable, équipe | Article 22 de l'Acte uniforme : traitements, chemin de révision, limites |

L'aide dans l'application, troisième partie de J14, n'est pas dans ce lot.

## 2. Plan du manuel et sources

| Chapitre | Sujet | Sources |
| --- | --- | --- |
| 1 | Avant de commencer | app/src/produit.rs, stockage/src/droits.rs |
| 2 | Premier lancement, choix du dossier, connexion | ui/accueil.slint, app/src/session.rs |
| 3 | Se repérer, tableau de bord | ui/navigation.slint, ui/tableau-de-bord.slint, app/src/tableau\_de\_bord.rs |
| 4 | Saisie, modèles, pièces jointes | ui/saisie.slint, app/src/saisie.rs, stockage/src/pieces.rs et modeles.rs |
| 5 | Brouillard, validation, erreur après validation | ui/saisie.slint, domaine/src/ecriture.rs et exercice.rs |
| 6 | Import de Kadenz | ui/import-kadenz.slint, app/src/import\_kadenz.rs, stockage/src/import.rs |
| 7 | Journaux, grand-livre, balance, exports | ui/livres.slint, crates/editions |
| 8 | Tiers, lettrage, balance âgée, banque | ui/tiers.slint, ui/lettrage.slint, ui/banque.slint |
| 9 | TVA | ui/tva.slint, app/src/tva.rs |
| 10 | Clôtures et à-nouveaux | ui/cloture.slint, app/src/cloture.rs, stockage/src/cloture.rs |
| 11 | États financiers et notes | ui/etats.slint, app/src/etats |
| 12 | Paramètres, utilisateurs, rôles | ui/reglages.slint, stockage/src/droits.rs |
| 13 | Sauvegarder et restaurer | ui/restauration.slint, stockage/src/sauvegarde.rs |
| 3.2, 5.3, 12.1 | Plan de comptes, Corriger, journal d'audit | ui/plan-comptes.slint, app/src/livres.rs, app/src/audit.rs |
| 11.3 | Système minimal de trésorerie (non atteignable par les écrans) | ui/etats-smt.slint, app/src/etats/smt.rs |

## 3. Données fictives des captures

Toutes les valeurs sont inventées pour les captures. Les montants n'ont aucun rapport avec un taux ou un tarif. Les comptes existent dans le plan du logiciel ; leur choix ne dit pas comment enregistrer une opération réelle.

| Champ | Valeur à taper |
| --- | --- |
| Nom de l'entreprise | Voltania Génie Électrique SARL |
| Forme juridique | SARL |
| Adresse / boîte postale | BP 0000, Ouagadougou (fictif) |
| RCCM | ESSAI-RCCM-0001 |
| IFU | ESSAI-IFU-0001 |
| Début, Fin | 01/01/2025, 31/12/2025 |
| Nom complet | Administratrice d'essai |
| Identifiant de connexion | essai |
| Mot de passe et confirmation | Mot-de-passe d'essai é1 |
| Dossier des sauvegardes | un dossier d'essai vide, hors des données du logiciel |
| Mot de passe des sauvegardes et confirmation | Sauvegarde d'essai é1 |
| Tiers | Client Essai Alpha (compte 4111), Fournisseur Essai Bêta (compte 4011) |

Écritures (Journal, Date, Référence de la pièce, Libellé, lignes) :

| Journal | Date | Référence | Libellé | Lignes |
| --- | --- | --- | --- | --- |
| VT | 15/01/2025 | FA-001 | Installation électrique, facture FA-001 | 4111 débit 107 000 ; 7061 crédit 100 000 ; 4432 crédit 7 000 |
| AC | 20/01/2025 | ACH-001 | Achat de fournitures, facture ACH-001 | 6055 débit 20 000 ; 4452 débit 1 400 ; 4011 crédit 21 400 |
| BQ | 30/01/2025 | REG-001 | Règlement de la facture FA-001 | 5211 débit 107 000 ; 4111 crédit 107 000 |
| BQ | 31/01/2025 | REG-002 | Règlement de la facture ACH-001 | 4011 débit 21 400 ; 5211 crédit 21 400 |

Relevé de banque d'essai (fichier releve-essai.csv, solde d'ouverture 0, solde de clôture 85 600) :

| Date | Libellé | Référence | Montant |
| --- | --- | --- | --- |
| 30/01/2025 | Virement reçu | REG-001 | 107000 |
| 31/01/2025 | Paiement fournisseur | REG-002 | -21400 |

Taux de TVA d'essai : libellé « Taux d'essai », taux 7, comptes 4432 et 4452.

Autres valeurs saisies pendant les essais : sous-comptes 57111 « Caisse d'essai » et 57112 « Caisse annexe d'essai » ; modèle « Facture de prestation » ; pièce jointe facture-FA-001.txt.

Fichier d'import journal-essai.csv : une vente VT du 10/02/2025, pièce FA-K01, « Vente d essai Kadenz » : 4111 débit 53 500 ; 7061 crédit 50 000 ; 4432 crédit 3 500.

## 4. Captures (dans `docs/captures/`)

| N° | Écran | État à montrer |
| --- | --- | --- |
| 01 | Premier lancement, Entreprise | champs remplis |
| 02 | Premier lancement, Récapitulatif | avant de terminer |
| 03 | Connexion | dossier Voltania |
| 04 | Choisir un dossier | une ligne |
| 05 | Tableau de bord | après les quatre écritures validées |
| 06 | Saisir une écriture | FA-001 complète, avant enregistrement |
| 07 | Saisir une écriture | une pièce jointe d'essai |
| 08 | Modèles | un modèle enregistré |
| 09 | Brouillard | quatre pièces choisies |
| 10 | Brouillard | confirmation de validation |
| 11 | Import de Kadenz | aperçu du fichier d'essai journal-essai.csv |
| 12 | Journaux | écritures de l'exercice 2025 |
| 13 | Grand-livre | compte 4111 |
| 14 | Balance | générale |
| 15 | Tiers | fiche Client Essai Alpha |
| 16 | Lettrage | proposition sur 4111 |
| 17 | Lettrage | balance âgée, « Arrêtée au » 29/01/2025 (avant les règlements) |
| 18 | Banque | importer un relevé, aperçu |
| 19 | Banque | rapprochement pointé |
| 20 | TVA | onglet État, janvier 2025 |
| 21 | Clôture | Périodes, janvier à clore |
| 22 | Clôture | Exercice, liste des contrôles |
| 23 | États financiers | Bilan |
| 24 | États financiers | Notes annexes, une note en tableau |
| 25 | Paramètres | Entreprise |
| 26 | Paramètres | Utilisateurs |
| 27 | Paramètres | Sauvegardes et restauration |
| 28 | Plan de comptes | liste par classe |
| 29 | Plan de comptes | ajout d'un sous-compte |
| 30 | Paramètres, Journal d'audit | sans filtre, aucune ligne de sauvegarde visible |
| 31 | Journaux, fiche | confirmation de « Corriger » |
| 32 | Journaux, fiche | écriture corrigée et ses liens |
| 33 | Banque | compte en sommeil, onglet Importer un relevé |

## 5. Reste après ce texte

1. Gestes du manuel non rejoués dans l'application :
   - Premier lancement et dossiers : « Abandonner » ; restauration depuis le premier lancement ou sans connexion ; « Rechercher » parmi plusieurs dossiers ; « Régler » du bandeau des sauvegardes.
   - Saisie : « Nouvelle écriture » ; reprise d'une ligne par un clic ; ouvrir ou retirer une pièce jointe ; « Utiliser », renommer et supprimer un modèle.
   - Brouillard : « Toutes », « Refusées », recherche, Espace, Échap, reprise d'une pièce par Entrée, pièce refusée.
   - Corriger : suppression de l'écriture exacte ; avertissement de TVA déjà liquidée.
   - Import de Kadenz : correspondances et confirmation d'une pièce répétée.
   - Plan de comptes : recherche et flèches.
   - Livres : mouvements d'un compte depuis la balance ; export Excel et CSV.
   - Tiers, lettrage, banque : créer un sous-compte depuis la fiche ; « Détacher » ; désactiver une fiche ; « Lettrer » à la main ; balance âgée des fournisseurs ; « Ajuster la lecture » ; « Annuler le dernier pointage ».
   - TVA : détail d'un montant ; « Retirer » un taux ; journaux de liquidation.
   - Clôture : « Voir le brouillard » ; alerte d'écart de la date du poste ; clôture de l'exercice ; affectation du résultat d'une entreprise individuelle ; « Reporter les à-nouveaux ».
   - États : « Répartir » ; « Enregistrer » une note ; export des états.
   - Paramètres : « Enregistrer » la fiche de l'entreprise ; « Créer les journaux par défaut » ; changer un rôle ou un mot de passe, « Désactiver », « Réactiver » ; « Modifier » le dossier des sauvegardes ; thème, menu en haut et animations ; filtres du journal d'audit.
2. Refaire toutes les captures après les corrections d'écran, avec Voltania sur une année complète.
3. Rejouer le Système minimal de trésorerie quand la création d'un dossier le proposera.
4. Faire relire la documentation des traitements par un comptable.
