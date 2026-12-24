# Sources officielles

| Version | Date | Changement |
| --- | --- | --- |
| 0.1 | 2026-12-24 | Premier relevé : Acte uniforme lu dans sa version texte (explnum\_id=2061), comptes et règles du SYSCOHADA repris de la spécification de l'export de Kadenz. |

Les règles comptables de ce logiciel viennent seulement des textes ci-dessous ou d'un comptable, jamais de mémoire ni d'un site secondaire (blog, éditeur de logiciel). Une page du plan de comptes prouve qu'un compte existe, pas qu'il convient à une opération : seul le fonctionnement des comptes le dit, et le reste se confirme auprès d'un comptable.

## 1. Les textes

- **Texte de référence** : Acte uniforme relatif au droit comptable et à l'information financière (AUDCIF) et Système comptable OHADA (SYSCOHADA révisé), Journal officiel de l'OHADA, numéro spécial du 15 février 2017.
- **Notice** de la bibliothèque numérique de l'OHADA : https://biblio.ohada.org/pmb/opac_css/index.php?lvl=notice_display&id=4847
- **explnum\_id=2061** : l'Acte seul, 54 pages, avec une couche de texte. https://biblio.ohada.org/pmb/opac_css/doc_num.php?explnum_id=2061
- **explnum\_id=2063** : version complète signée, 1 246 pages scannées (images), avec le SYSCOHADA révisé en annexe : plan de comptes, fonctionnement des comptes, modèles des états financiers. Les numéros de page cités sont ceux du PDF ; page imprimée = page du PDF moins 3. https://biblio.ohada.org/pmb/opac_css/doc_num.php?explnum_id=2063
- **Copie dans le dépôt** : téléchargées le 2026-12-24 avec l'accord de l'utilisateur, dans sources/ : audcif_jo-ohada-15-02-2017-ocr-acte_uniforme.pdf (explnum_id=2061, 5,7 Mo, SHA-256 6444eb3865dc866a3a986e241c41a41e96045b9263b9a77a8992c7398dac17a6) et audcif_jo-ohada-15-02-2017.pdf (explnum_id=2063, 81,4 Mo, SHA-256 d5ecb380984b792c4d586b0efa77931249a4c0c25daf39d3c50b27648dd05300).
- **Réserve de lecture** : la couche de texte de 2061 est par endroits une reconnaissance de caractères abîmée (articles 6, 13, 18, 19 et 23 notamment). Une citation se relit sur l'image du PDF avant de devenir une règle du code.

## 2. Ce que l'Acte uniforme impose à la tenue des comptes

Relevé le 2026-12-24 dans explnum\_id=2061. La colonne de droite dit ce que le logiciel devrait en tirer : c'est une proposition, pas une lecture du texte.

| Article | Ce que dit le texte | Conséquence proposée pour le logiciel |
| --- | --- | --- |
| 5 | Le SYSCOHADA est le système comptable unique des États parties. Ne lui sont pas soumis : établissements de crédit et de microfinance, acteurs du marché financier, assurance et réassurance, sécurité et prévoyance sociales, entités à but non lucratif. | Ces entités restent hors de la cible. |
| 7 | Exercice de douze mois, qui coïncide avec l'année civile ; premier exercice plus court ou plus long selon le semestre du début ; liquidation comptée pour un seul exercice. | Exercice civil par défaut, premier exercice de durée libre. |
| 8 | Jeu complet d'états financiers annuels : Bilan, Compte de résultat, Tableau des flux de trésorerie, Notes annexes. Normes IFRS en plus pour les entités cotées ou faisant appel public à l'épargne. | Les quatre états du Système normal ; IFRS hors périmètre. |
| 11 et 13 | Deux systèmes : Système normal, et Système minimal de trésorerie (SMT) pour les petites entités dont le chiffre d'affaires hors taxes annuel est inférieur à 60 millions de FCFA (négoce), 40 millions (artisanat et assimilés) ou 30 millions (services), sauf option. | Choisir le ou les systèmes servis (question du cahier des charges). |
| 15 | Enregistrement exhaustif, au jour le jour et sans retard ; traitement en temps opportun ; documents fournis dans les délais légaux. | Saisie courante simple, rien de différé par conception. |
| 16 | Manuel des procédures comptables ; enregistrement opération par opération dans l'ordre de la date de valeur comptable (date d'émission de la pièce ou de réception de la pièce externe) ; récapitulation par période d'un mois au plus ; inventaire physique du patrimoine. | Date de valeur sur chaque écriture ; périodes mensuelles ; aide à l'inventaire. |
| 17 | Langue officielle et monnaie légale de l'État ; partie double (total débit égal au total crédit) ; pièces justificatives datées, classées, référencées ; ordre chronologique ; chaque enregistrement indique origine, imputation, contenu et référence de la pièce ; plan de comptes normalisé du SYSCOHADA ; livres obligatoires et procédures agréées. | Refus de toute écriture déséquilibrée ; référence de pièce obligatoire ; monnaie et langue liées au pays du dossier. |
| 18 | Comptes groupés en classes, numérotés à deux chiffres ou plus ; subdivisions permises si besoin ; regroupement permis si les états financiers restent établis. | Plan SYSCOHADA livré, subdivisions ajoutées par l'entreprise. |
| 19 | Livres obligatoires : livre-journal, grand-livre, balance générale (solde d'ouverture, cumuls débit et crédit, solde à la date), livre d'inventaire (Bilan, Compte de résultat, Tableau des flux de trésorerie, résumé de l'inventaire). Journaux auxiliaires permis, centralisés au moins une fois par mois. | Éditions de ces quatre livres ; journaux auxiliaires centralisés chaque mois. |
| 20 | Livres tenus sans blanc ni altération ; erreur de l'exercice en cours corrigée par inscription en négatif puis écriture exacte ; erreur significative d'un exercice antérieur corrigée par le report à nouveau, avec information dans les Notes annexes. | Aucune modification ni suppression d'une écriture validée : contre-passation seulement. |
| 21 et 28 | Le SMT tient une comptabilité de trésorerie et établit Bilan, Compte de résultat et Notes annexes, en tenant compte des variations de stocks, de créances et de dettes significatives. | Mode SMT distinct, si retenu. |
| 22 | Traitement informatique : origine, contenu et imputation saisis et restituables sur papier ; irréversibilité, validation au terme de chaque période d'un mois au plus ; « clôture informatique » au moins trimestrielle, au plus tard à la fin du trimestre suivant ; une opération dont la date de valeur tombe dans une période close s'enregistre au premier jour de la période ouverte, sa date de valeur mentionnée à part ; intégrité et conservation ; chemin de révision et documentation des traitements accessibles au contrôle ; états numérotés et datés ; une donnée reçue d'un autre système appuyée d'une pièce probante. | Validation mensuelle et clôture trimestrielle bloquantes ; date de valeur gardée à côté de la date d'enregistrement ; journal d'audit ; éditions numérotées et datées ; pièce probante pour chaque import (écritures venues de Kadenz). |
| 23 | États financiers arrêtés dans les quatre mois qui suivent la clôture de l'exercice ; date d'arrêté mentionnée (texte abîmé, à relire sur l'image). | Rappel d'échéance, si retenu. |
| 24 | Livres et pièces justificatives conservés pendant dix ans. | Conservation et lecture des dossiers sur dix ans, sauvegardes comprises. |
| 34 | Bilan d'ouverture égal au bilan de clôture précédent ; pas de compensation non fondée ; présentation identique d'un exercice à l'autre ; chiffres de l'exercice précédent sur chaque poste. | À-nouveaux automatiques ; colonne N-1 dans les états. |
| 44 | Biens interchangeables : premier entré premier sorti ou coût moyen pondéré, même méthode pour des stocks semblables (relevé page 31 du PDF par la spécification de Kadenz). | Kadenz valorise au coût moyen pondéré : méthode permise. |
| 66 et 67 | Livre-journal et livre d'inventaire cotés et paraphés par la juridiction ; en informatique, des documents électroniques peuvent en tenir lieu s'ils sont identifiés, numérotés et datés dès leur établissement, par des moyens légaux garantissant chronologie, irréversibilité et intégrité. | Éditions électroniques numérotées et datées, avec empreinte ; les « moyens légaux » de chaque pays restent à vérifier. |

## 3. Comptes et règles déjà relevés dans le SYSCOHADA

Repris de la spécification de l'export de Kadenz (version 0.5 du 2026-11-16, copie dans `reference-kadenz/`), relevés page par page dans explnum\_id=2063, six pages relues par une seconde session. Tous **à confirmer par un comptable** pour leur emploi.

| Compte | Libellé officiel | Page du PDF |
| --- | --- | --- |
| 401 / 4011 | Fournisseurs, dettes en compte / Fournisseurs | 240 |
| 411 / 4111 | Clients / Clients | 241 |
| 419 / 4191 | Clients créditeurs / Clients, avances et acomptes reçus | 242 |
| 4198 | Clients, rabais, remises, ristournes et autres avoirs à accorder | 242 |
| 443 | État, T.V.A. facturée | 243 |
| 4431 | T.V.A. facturée sur ventes | 243 |
| 4432 | T.V.A. facturée sur prestations de services | 243 |
| 4433 | T.V.A. facturée sur travaux | 243 |
| 4441 | État, T.V.A. due | 244 |
| 447 | État, impôts retenus à la source | 244 |
| 513 | Chèques à encaisser | 250 |
| 515 | Cartes de crédit à encaisser | 250 |
| 521 / 5211 | Banques locales / Banques en monnaie nationale | 250 |
| 552 | Monnaie électronique - téléphone portable | 251 |
| 571 / 5711 | Caisse siège social / Caisse en monnaie nationale | 252 |
| 701 / 7011 | Ventes de marchandises / dans la Région | 262 |
| 7019 | Rabais, remises, ristournes accordés (non ventilés) | 262 |
| 705 / 7051 | Travaux facturés / dans la Région | 263 |
| 706 / 7061 | Services vendus / dans la Région | 263 |

Règles lues dans le fonctionnement du compte 70 (pages 469 à 471 du PDF) :

- Le compte 70 enregistre les ventes de marchandises, les travaux et les services rendus à des tiers ; le 701 est ouvert par les entités commerciales.
- Prix de vente : prix facturé, net des taxes collectées, rabais et remises déduits quand ils figurent sur la facture.
- Vente : crédit du 70 (hors taxes), crédit du 443 (taxes), débit du 41 ou d'un compte de trésorerie.
- Retours et rabais hors facture : débit du 70 et du 443, crédit du 41.
- Escomptes de règlement : débit du 673, même déduits sur la facture.

Le sens de « Région » (7011 ou 7012) est donné par une note de bas de page qui n'a pas été lue.

## 4. Ce qui reste à réunir

- **Plan de comptes complet** (classes 1 à 9) et **fonctionnement des comptes**, transcrits depuis explnum\_id=2063, page par page, avec relecture. Pages à repérer : seules celles de la section 3 sont connues.
- **Modèles des états financiers** du Système normal et du SMT (tracés de l'annexe), pour les éditions.
- **Note de bas de page « Région »** du plan de comptes.
- **Fiscalité du pays visé** : TVA (taux, exigibilité à la facture ou à l'encaissement), déclarations, mentions obligatoires, « moyens légaux » de l'article 67. Aucune source tant que le premier pays n'est pas choisi.
- **Avis d'un comptable** sur le plan de comptes par défaut et les écritures types.
