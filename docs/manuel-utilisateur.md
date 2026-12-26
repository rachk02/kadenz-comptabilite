# Kadenz Comptabilité : manuel utilisateur

Ce manuel décrit la version en préparation de Kadenz Comptabilité. Les mots entre guillemets « » sont ceux que vous lisez à l'écran. Les captures montrent une entreprise fictive, Voltania Génie Électrique SARL.

> **Plan de comptes et états à confirmer par votre comptable** Cette mention accompagne le logiciel et ses fichiers tant qu'un comptable ne les a pas relus. Le manuel explique les gestes ; il ne dit pas quel compte employer pour une opération.

## 1. Avant de commencer

Kadenz Comptabilité tient la comptabilité d'une ou plusieurs entreprises sur un poste, selon le plan de comptes SYSCOHADA. Chaque entreprise a son « dossier ». Dans cette version, le dossier est créé pour le Burkina Faso, en francs CFA (FCFA), en Système normal. Le franc CFA n'a pas de décimales : les montants sont des nombres entiers.

Chaque personne se connecte avec son compte et son rôle :

| Rôle | Ce qu'il permet |
| --- | --- |
| « Administrateur » | Tous les droits, utilisateurs compris |
| « Comptable » | Tout, sauf la gestion des utilisateurs, la lecture du journal d'audit et la restauration d'une sauvegarde |
| « Saisie » | Consulter et saisir, sans exporter ni valider |
| « Consultation » | Consulter et exporter |

Le droit de saisir comprend aussi le lettrage, l'import d'un relevé de banque, le pointage et les fiches des clients et fournisseurs.

## 2. Premier lancement, choix du dossier, connexion

### 2.1 Créer un dossier

Au premier lancement, l'écran « Première installation » vous guide en cinq étapes : « Entreprise », « Exercice », « Administrateur », « Sauvegardes », « Récapitulatif ». Les boutons « Précédent » et « Suivant » font passer d'une étape à l'autre.

1. **Entreprise.** Remplissez « Nom de l'entreprise » (obligatoire), puis « Forme juridique », « Adresse / boîte postale », « RCCM » et « IFU ».
2. **Exercice.** « Pays », « Monnaie » et « Système comptable » sont affichés. Sous « Premier exercice », saisissez « Début » et « Fin » au format JJ/MM/AAAA. Le début se situe entre 2018 et l'année qui suit l'année en cours. Le premier exercice finit un 31 décembre ; il peut dépasser l'année civile s'il commence au second semestre (article 7 de l'Acte uniforme).
3. **Administrateur.** « Nom complet », « Identifiant de connexion » (sans espace), « Mot de passe » (8 caractères au moins) et « Confirmation du mot de passe ».
4. **Sauvegardes.** « Dossier des sauvegardes » : un chemin complet, de préférence sur un autre disque, externe ou partage réseau. Il ne peut pas être dans le dossier des données du logiciel. Puis « Mot de passe des sauvegardes » (8 caractères au moins) et sa confirmation.
5. **Récapitulatif.** Relisez, puis choisissez « Terminer l'installation ».

> **Notez le mot de passe des sauvegardes** Sans ce mot de passe, aucune sauvegarde ne se restaure, et l'éditeur ne peut pas le retrouver.

![Capture 01 : Premier lancement, étape Entreprise, champs de Voltania remplis](captures/01.png)

![Capture 02 : Premier lancement, étape Récapitulatif](captures/02.png)

Le pays, la monnaie, le système et les exercices ne se modifient pas ensuite. « Abandonner » quitte la création ; après confirmation, ce qui a été saisi est perdu.

Sur un ordinateur neuf ou remis en service, la première étape propose « Restaurer une sauvegarde » au lieu de créer un dossier (chapitre 13).

### 2.2 Choisir un dossier et se connecter

Avec plusieurs entreprises, l'écran « Choisir un dossier » montre une ligne par dossier, avec son exercice et sa dernière ouverture. « Rechercher » filtre la liste. « Nouveau dossier » en crée un autre.

Sur l'écran « Connexion », saisissez « Identifiant » et « Mot de passe », puis « Se connecter ». « Changer de dossier » revient à la liste.

![Capture 03 : Connexion au dossier Voltania](captures/03.png)

![Capture 04 : Choisir un dossier](captures/04.png)

## 3. Se repérer

Le menu est à gauche : « Tableau de bord », puis les groupes « Saisie », « Livres », « Suivi » et « Fin de période », et les « Paramètres ». **Ctrl+B** replie ou déplie ce menu. Vous pouvez aussi le placer en haut de la fenêtre (chapitre 12).

Le plan de comptes se consulte et se complète dans la page « Plan de comptes » (chapitre 3.2).

Si le bandeau « Les sauvegardes ne sont pas réglées : aucune ne se fait. » apparaît, choisissez « Régler ».

### 3.1 Le tableau de bord

Le « Tableau de bord » ne compte que les écritures validées de l'exercice et de la période choisis.

- Quatre cartes : « Trésorerie », « Créances », « Dettes », « Résultat provisoire ». Choisissez une carte pour voir les écritures qui composent son montant, puis « Revenir ».
- « Trésorerie à la fin de chaque mois » : une courbe.
- « À traiter » : ce qui demande votre attention, par exemple « À-nouveaux absents », « Écritures à valider », « Compte d'attente non soldé » ou l'échéance de la clôture. Le texte « Aucune alerte. Les pièces jointes ne sont pas encore vérifiées. » signifie que rien d'autre n'est signalé.
- « Dernière sauvegarde » et sa date.

![Capture 05 : Tableau de bord après les écritures d'essai](captures/05.png)

### 3.2 Le plan de comptes

La page « Plan de comptes » montre les comptes rangés par classe. « Rechercher : numéro ou libellé » filtre la liste. Les flèches **Haut** et **Bas** parcourent la liste, **Gauche** et **Droite** replient ou déplient ; depuis la liste, **Échap** efface la recherche ou ferme la fiche. La fiche d'un compte dit s'il vient du plan officiel SYSCOHADA ou s'il a été ajouté par l'entreprise, et s'il est actif ou en sommeil.

Modifier le plan demande le rôle « Administrateur » ou « Comptable » ; les autres lisent « Lecture seule : votre rôle ne permet pas de modifier le plan. »

- **Ajouter un sous-compte** : « Nouveau sous-compte », saisissez « Numéro » et « Libellé », puis « Enregistrer ». Le numéro prolonge celui d'un compte existant qui n'a pas d'écriture. Les comptes 131 et 139, qui reçoivent le résultat à la clôture, et un compte qui porte un relevé de banque ne se subdivisent pas.
- **Mettre en sommeil** : « Mettre en sommeil », puis confirmez. Le compte n'est plus proposé à la saisie ; il reste dans les livres et les états. Un solde à reporter bloquera la clôture de l'exercice. Un compte qui a des sous-comptes actifs ne s'endort qu'après eux. Au Lettrage et à la Banque, il reste proposé, marqué « en sommeil ».
- **Réveiller** : « Réveiller » sur la fiche. Un sous-compte dont le compte parent dort se réveille après lui.
- **Supprimer** : seulement un sous-compte ajouté par l'entreprise, sans écriture, sans sous-compte, rattaché à aucun tiers et utilisé nulle part ailleurs. Un compte du plan officiel ne se supprime pas : il peut être mis en sommeil.

![Capture 28 : Plan de comptes](captures/28.png)

![Capture 29 : Ajout d'un sous-compte](captures/29.png)

## 4. Saisir une écriture

Une écriture se saisit dans « Saisie », « Saisir une écriture », onglet « Écriture ». Elle reste d'abord au brouillard : vous pouvez encore la reprendre ou la supprimer.

### 4.1 Les champs

1. « Journal » : tapez son code ou son nom. Les journaux d'un nouveau dossier sont Ventes (VT), Achats (AC), Banque (BQ), Caisse (CA), Opérations diverses (OD) et À-nouveaux (AN).
2. « Date » : la date de la pièce, JJ/MM/AAAA.
3. « Référence de la pièce » : le numéro de la facture ou du reçu.
4. « Libellé ».
5. « Origine » : « Saisie manuelle » est déjà écrit.
6. Chaque ligne : « Compte » (numéro ou nom), puis « Débit (FCFA) » ou « Crédit (FCFA) ». Le montant s'écrit en chiffres, les milliers séparés par une espace. Quand les montants sont vides, le logiciel propose ce qui manque pour équilibrer.

**Entrée** passe au champ suivant ; dans un montant, elle ajoute la ligne. Sous les lignes, le logiciel indique « Il manque … au débit » ou « au crédit », puis « Écriture équilibrée ».

Quand le compte est vide et que l'écriture est équilibrée, **Entrée** enregistre la pièce au brouillard. Vous pouvez aussi choisir « Enregistrer » ou faire **Ctrl+S**. « Nouvelle écriture » (**Ctrl+N**) passe à la pièce suivante ; une pièce commencée reste au brouillard.

Pour reprendre une ligne : **Ctrl+Haut** ou un clic. Pour la retirer : **Ctrl+Suppr** ou la croix au survol (« Retirer la ligne »).

Une écriture doit avoir : un journal, une date dans un exercice du dossier, une référence, un libellé, une origine, au moins deux lignes et deux comptes, aucun montant nul, et un débit égal au crédit.

![Capture 06 : Saisie de la facture FA-001, avant enregistrement](captures/06.png)

### 4.2 Joindre la pièce justificative

« Joindre un fichier » (**Ctrl+J**) attache un document à la pièce. Formats acceptés : pdf, png, jpg, jpeg, tif, tiff, bmp, txt, csv, xlsx, docx. Un fichier ne dépasse pas 5 Mo et une écriture en a 10 au plus. Le fichier est gardé quand la pièce est enregistrée. Un clic sur son nom l'ouvre ; « Retirer la pièce jointe » l'enlève.

> **Avant de valider** Une fois l'écriture validée, ses pièces jointes ne changent plus et aucune ne s'ajoute.

![Capture 07 : Pièce avec un fichier joint](captures/07.png)

### 4.3 Les modèles

Pour une écriture qui revient, ouvrez « Autres actions » et choisissez « Enregistrer comme modèle », donnez un « Nom du modèle », puis « Enregistrer le modèle ». Dans l'onglet « Modèles », **Entrée** ou un double-clic (« Utiliser ») reprend le modèle dans la saisie. **Suppr** le supprime ; les écritures déjà saisies restent. Le menu des actions d'un modèle propose aussi « Renommer » et « Supprimer ». Deux modèles ne portent pas le même nom.

![Capture 08 : Liste des modèles](captures/08.png)

## 5. Valider

### 5.1 Le brouillard

« Saisie », « Brouillard » liste les pièces qui attendent. « Toutes » ou « Refusées » filtrent la liste ; « Rechercher (Ctrl+F) » cherche une pièce.

- **Haut** et **Bas** déplacent la sélection ; **Espace** coche ou décoche.
- « Tout choisir » (**Ctrl+A**) ; « Tout décocher » (**Échap**).
- **Entrée** ou un double-clic reprend la pièce dans la saisie.
- « Supprimer » (**Suppr**) retire les brouillards choisis, avec leurs pièces jointes, après confirmation.
- « Valider » (**Ctrl+S**) valide les pièces choisies.

![Capture 09 : Brouillard avec les quatre pièces choisies](captures/09.png)

### 5.2 La validation

Le logiciel demande confirmation. Une écriture validée reçoit un numéro, propre à son journal et à son exercice. **Elle ne peut plus être ni modifiée ni supprimée**, ses pièces jointes non plus.

Une pièce refusée reste au brouillard avec la raison sur sa ligne ; les autres sont validées. Le message donne le nombre de validées et de refusées.

![Capture 10 : Confirmation de validation](captures/10.png)

Si la date de la pièce tombe dans un mois déjà clôturé, l'écriture est enregistrée au premier jour de la période encore ouverte ; la date de la pièce est conservée à part.

### 5.3 Corriger une erreur découverte après la validation

L'article 20 de l'Acte uniforme prévoit qu'une erreur de l'exercice en cours se corrige par une inscription en négatif, suivie de l'écriture exacte. La commande « Corriger » le fait. Elle demande le droit de valider (« Administrateur » ou « Comptable »).

1. Dans « Livres », « Journaux », ouvrez la fiche de l'écriture et choisissez « Corriger ».
2. Lisez la confirmation, puis confirmez. Elle annonce la date d'enregistrement de l'inscription en négatif ; la date de valeur ne change pas. Les lettrages et pointages de l'écriture seront défaits.
3. L'inscription en négatif est validée aussitôt, et l'écriture exacte attend au brouillard, avec les mêmes lignes et les mêmes pièces jointes. Rectifiez l'erreur et validez-la.

La fiche montre ensuite les liens : « Corrigée en négatif par », « Annule en négatif », « Écriture exacte », « Écriture exacte qui remplace ».

« Corriger » ne répond pas, et dit pourquoi, pour une écriture déjà corrigée, pour une inscription en négatif (« Une correction ne se corrige pas. »), pour les à-nouveaux reportés par la clôture et pour une écriture d'un exercice antérieur. Pour une erreur significative commise au cours d'un exercice antérieur, l'article 20 de l'Acte uniforme demande un ajustement du compte report à nouveau ; toute correction, sur l'exercice en cours, d'une erreur commise sur un exercice antérieur fait aussi l'objet d'une information dans les Notes annexes. Voyez-le avec votre comptable.

Si vous supprimez du brouillard l'écriture exacte, la confirmation prévient que l'écriture restera annulée sans remplaçante, et la fiche de l'écriture d'origine l'indique.

**TVA déjà liquidée.** Si la correction tombe dans un mois dont la liquidation de TVA est passée, la confirmation le dit : « la liquidation est à revoir, le logiciel ne la recalcule pas. » Limite : une liquidation saisie à la main en cours de mois n'est pas signalée.

La saisie ordinaire n'accepte pas les montants négatifs.

![Capture 31 : Confirmation de « Corriger »](captures/31.png)

![Capture 32 : Fiche d'une écriture corrigée](captures/32.png)

## 6. Importer le journal de Kadenz

La page « Saisie », « Import de Kadenz » reprend le journal des ventes et des encaissements exporté par Kadenz au format CSV. Rien n'est écrit avant que vous l'ayez vu et confirmé. Importer demande le droit de valider : les écritures importées sont validées et numérotées aussitôt, sans passer par le brouillard.

1. « Parcourir » : choisissez le fichier. Le logiciel accepte le fichier tel que Kadenz le produit. Un fichier provisoire (nom contenant « -provisoire ») est refusé.
2. Sous « Comptes et journaux à faire correspondre », indiquez le compte ou le journal de votre dossier pour ce que le logiciel ne reconnaît pas.
3. L'aperçu montre chaque pièce : « Date », « Journal », « Pièce », « Libellé », « Montant », « État ». Une pièce déjà enregistrée est ignorée.
4. Une pièce qui répète une ligne demande votre accord : « Confirmer cette pièce », ou « Tout accepter ».
5. « Importer », puis confirmez.

Le même fichier ne s'importe pas deux fois. Le fichier importé est gardé dans le dossier comme pièce probante.

![Capture 11 : Aperçu d'un import de Kadenz](captures/11.png)

## 7. Les livres

Les trois pages du groupe « Livres » montrent les écritures validées. En haut, choisissez l'exercice et la période (« Exercice entier » ou un mois).

### 7.1 Journaux

Onglet « Écritures » : toutes les écritures, filtrables par journal. « Libellé, pièce, montant, compte » lance une recherche (**Ctrl+F**). Un clic sur une ligne ouvre la fiche de l'écriture, avec ses « Pièces jointes » (« Ouvrir ») et le bouton « Corriger » (chapitre 5.3). Onglet « Centralisation » : les totaux par mois et par journal. La centralisation n'a pas d'export.

![Capture 12 : Journaux, exercice 2025](captures/12.png)

### 7.2 Grand-livre

Saisissez un « Numéro de compte » pour voir ses mouvements : solde d'ouverture, solde à chaque ligne et total.

![Capture 13 : Grand-livre du compte 4111](captures/13.png)

### 7.3 Balance

La balance « Générale » montre pour chaque compte « Ouverture débit », « Ouverture crédit », « Mouvements débit », « Mouvements crédit », « Solde débiteur », « Solde créditeur ». « Comptes de tiers (40 et 41) » limite la liste aux clients et fournisseurs. Choisissez un compte pour voir ses mouvements, puis « Revenir ».

![Capture 14 : Balance générale](captures/14.png)

### 7.4 Exporter

Le bouton « Exporter » propose PDF, Excel ou CSV. Il est absent pour le rôle « Saisie ». Chaque fichier porte le nom de l'entreprise, l'exercice, la période, un numéro d'édition, la date, la mention « Provisoire » ou « Définitive », un code de contrôle (« Empreinte de l'édition ») et la mention à confirmer par votre comptable.

Une édition est « Définitive » quand tous les mois qu'elle couvre sont clôturés ; sinon elle est « Provisoire ».

## 8. Clients, fournisseurs et banque

### 8.1 Fiches des tiers

Dans « Suivi », « Tiers », « Nouveau tiers » crée une fiche.

1. « Nom », puis le type : « Client », « Fournisseur » ou « Les deux ».
2. « Adresse », « Téléphone », « Localisation », « IFU », « RCCM », « Régime d'imposition ».
3. « Comptes rattachés (41 pour un client, 40 pour un fournisseur) » : « Rattacher un compte : numéro ou nom », ou « Ou créer un sous-compte : son numéro » puis « Créer le compte » (ce dernier demande le rôle Administrateur ou Comptable ; la page « Plan de comptes » le permet aussi). « Détacher » enlève un compte.
4. « Enregistrer ».

L'onglet « Écritures » montre les écritures des comptes rattachés. Une fiche ne se supprime pas : décochez « Fiche active » pour la désactiver ; « Fiches désactivées » les réaffiche. Cherchez avec « Rechercher : nom, téléphone, localisation, IFU ».

![Capture 15 : Fiche Client Essai Alpha](captures/15.png)

### 8.2 Lettrage

Lettrer, c'est réunir les lignes d'un compte client ou fournisseur qui se soldent, par exemple une facture et son règlement. Les écritures ne changent pas et un lettrage peut être défait.

1. « Suivi », « Lettrage », onglet « Lignes du compte ». Choisissez « Compte 40 ou 41 ».
2. Cochez les lignes dont le débit égale le crédit, puis « Lettrer ». Ou « Proposer » : les propositions sont surlignées ; « Accepter » une par une ou « Accepter tout ».
3. « Non lettrées », « Lettrées », « Toutes » filtrent la liste. « Délettrer » défait un lettrage.

![Capture 16 : Proposition de lettrage sur le compte 4111](captures/16.png)

### 8.3 Balance âgée

Onglet « Balance âgée » : « Clients » ou « Fournisseurs », « Arrêtée au » une date, « Tranches (jours) ». L'âge se compte depuis la date de valeur. Débit positif, crédit négatif.

![Capture 17 : Balance âgée](captures/17.png)

### 8.4 Rapprochement bancaire

« Suivi », « Banque ». Choisissez le « Compte de trésorerie » (classe 5).

Si le compte choisi est en sommeil, l'onglet « Importer un relevé » affiche « Ce compte est en sommeil. » et, pour les rôles qui le peuvent, le bouton « Réveiller ». L'import reste possible.

**Importer le relevé** (onglet « Importer un relevé ») :

1. « Parcourir » : un relevé CSV ou Excel.

2. « Solde d'ouverture (FCFA) » et « Solde de clôture (FCFA) » du relevé. La lecture du fichier (séparateur, format des dates, colonnes) est devinée ; « Ajuster la lecture » permet de la corriger. Elle est retenue pour ce compte.
3. Vérifiez l'aperçu, puis « Importer » et confirmez.

Le solde d'ouverture et les mouvements doivent donner le solde de clôture, et le relevé doit suivre le précédent. Un même relevé ne s'importe pas deux fois. « Retirer le dernier relevé » est possible tant qu'il n'est pas pointé.

**Pointer** (onglet « Rapprochement ») : saisissez « Arrêté au » ; cochez les lignes des livres et du relevé qui se répondent, puis « Pointer ». Les montants des deux côtés doivent être égaux. Pour revenir en arrière, « Annuler le dernier pointage » défait le pointage que vous venez de faire. « Dépointer » est au bout d'une ligne pointée tant qu'elle reste à l'écran, ici marquée « Incomplet » : les lignes entièrement rapprochées à la date « Arrêté au » ne sont pas listées. Pour les retrouver, choisissez une date « Arrêté au » qui tombe entre les lignes du même pointage. L'écran montre le « Solde des livres (FCFA) », le « Solde de la banque (FCFA) » et l'« Écart inexpliqué (FCFA) ». « Rien en suspens : les livres et le relevé concordent. » signifie que tout est rapproché.

![Capture 33 : Compte en sommeil à la Banque](captures/33.png)

![Capture 18 : Aperçu du relevé d'essai](captures/18.png)

![Capture 19 : Rapprochement pointé](captures/19.png)

## 9. TVA : état préparatoire

« Fin de période », « TVA ». Cet état reprend les comptes 443 (TVA facturée), 445 (TVA récupérable) et 444. **Ce n'est pas une déclaration** : aucun formulaire officiel, aucune échéance.

Onglet « État » : choisissez l'exercice et la période. L'écran donne « Collectée », « Déductible », « Solde » et « Due (444) », le détail « Par mois », « Par taux » et « Par compte ». Choisissez un montant pour voir ses écritures. Si « Due (444) » diffère du solde, une ligne dit pourquoi.

Onglet « Réglages » (rôles « Administrateur » et « Comptable ») :

- les taux : « Libellé du taux », « Taux en % », « Comptes 443 ou 445 », puis « Ajouter » ; « Retirer » enlève un taux. Aucun taux n'est fourni par le logiciel ;
- les journaux de liquidation : leurs lignes 443 et 445 sont mises à part des mouvements.

L'état de TVA n'a pas de bouton d'export dans cette version.

![Capture 20 : TVA, janvier 2025](captures/20.png)

## 10. Clôtures et à-nouveaux

La page « Fin de période », « Clôture » a deux onglets : « Périodes » et « Exercice ». Une clôture **ne se défait pas**. Elle demande le rôle « Administrateur » ou « Comptable ».

### 10.1 Clôturer un mois

Onglet « Périodes ». Les mois sont « Close », « Prochaine à clore » ou « Ouverte », avec le nombre de brouillards à valider. On clôture toujours le plus ancien mois ouvert, et seulement quand il est terminé et qu'aucun brouillard n'est daté dans ce mois ou avant. « Voir le brouillard » mène aux pièces à traiter. Le bouton porte le nom du mois, par exemple « Clôturer janvier 2025 ».

Après la clôture, plus aucune écriture ne s'enregistre dans ce mois. Le dernier mois de l'exercice se ferme avec la clôture de l'exercice.

En haut, un message rappelle la date limite de la clôture informatique prévue à l'article 22 (au moins une fois par trimestre, au plus tard à la fin du trimestre suivant). Le texte ne précisant pas comment compter ce trimestre, le logiciel montre la date la plus proche et donne les deux lectures au survol. Ce message n'empêche rien.

**La date de l'ordinateur.** La clôture compare la date du poste aux dates du journal d'audit. Si un trou de plus de 31 jours apparaît, la confirmation ajoute un bloc « Écart de plus de 31 jours » : « Opération avant l'écart », puis « Date du poste » ou « Opération après l'écart », et « Vérifiez la date du poste ». Le bouton devient « Clôturer malgré l'écart » et la confirmation est inscrite au journal d'audit. Vérifiez la date de votre ordinateur avant de confirmer. La connexion, les sauvegardes et les éditions ne comptent pas comme des opérations.

Limite : une date avancée par étapes de 31 jours au plus ne provoque aucun avertissement.

![Capture 21 : Clôture, onglet Périodes](captures/21.png)

### 10.2 Clôturer l'exercice

Avant : passez vos écritures d'inventaire et de régularisation, validez-les, clôturez les mois précédents, et créez l'exercice suivant (bouton « Créer l'exercice » suivi de l'année ; un exercice créé ne se supprime pas).

L'onglet « Exercice » montre les contrôles, chacun « Conforme », « Bloque la clôture », « À voir » ou « Non vérifié » :

- « Les exercices précédents sont clos » ;
- « Les mois qui précèdent le dernier sont clos » ;
- « L'exercice est terminé » ;
- « Aucun brouillard à valider jusqu'à la fin de l'exercice » ;
- « Tous les brouillards ont une date de valeur » ;
- « L'exercice suivant existe » et « L'exercice suivant n'a aucune période close » ;
- « Le bilan d'ouverture est le bilan de clôture précédent (article 34) » ;
- « Le report ne doublerait pas une ouverture déjà saisie » ;
- « Aucun brouillard d'à-nouveaux n'attend dans l'exercice suivant » ;
- « Les comptes à reporter sont ouverts et imputables » ;
- « Comptes de la classe 9 » ;
- « Les virements internes et comptes de liaison sont soldés » (signalé, sans bloquer ; choix du logiciel) ;
- « Le résultat antérieur est affecté » ;
- « La chaîne des écritures est intacte » : le logiciel relit les écritures validées ;
- pour un dossier au Système minimal de trésorerie, « Les écritures de trésorerie sont ventilées », avec le bouton « Voir les écritures à ventiler » (chapitre 11.3).

La clôture enregistre les à-nouveaux au premier jour de l'exercice suivant, dans le journal AN, et ferme le dernier mois. Les soldes de la classe 9 ne sont pas reportés. Le résultat reste au compte 131 ou 139 : **son affectation se saisit**, comme une écriture, sur les indications de votre comptable.

Pour une entreprise individuelle, cochez d'abord « Entreprise individuelle » (« Paramètres », « Entreprise », « Résultat de l'exercice » : « Proposer de virer le résultat au compte 103, capital personnel. Rien n'est écrit sans validation. »). La page « Clôture » propose alors « Mettre l'affectation au brouillard » quand un résultat reste à affecter à l'ouverture de l'exercice ; relisez l'écriture, puis validez-la.

Si un exercice a été clos sans à-nouveaux, « Reporter les à-nouveaux » les enregistre.

![Capture 22 : Clôture, onglet Exercice](captures/22.png)

## 11. États financiers

« Fin de période », « États financiers » : onglets « Bilan », « Compte de résultat », « Flux de trésorerie », « Notes annexes », avec la colonne de l'exercice précédent. Choisissez un montant pour voir les comptes et les écritures qui le composent.

- **À répartir** : quand un compte peut aller dans plusieurs postes, le logiciel vous le demande (« Répartir ») et retient votre réponse pour l'exercice.
- **Comptes signalés** : les comptes sans poste ou mal placés sont montrés avec leur montant. Le logiciel ne les range pas d'office.
- Certains rattachements sont des choix du logiciel, non cités par le texte officiel ; ils sont écrits sous l'état concerné.
- Les montants qui ne peuvent pas être calculés sont « À saisir » ou « Non calculé ».
- Règles de rattachement, à confirmer par votre comptable : les charges hors activités ordinaires (compte 83) entrent dans la capacité d'autofinancement globale ; le compte 4794 est une dette financière ; les comptes 4751 et 4752 sont tenus hors des variations de l'exploitation ; au bilan, les clients créditeurs et les fournisseurs débiteurs ne sont plus compensés avec les autres et vont à un poste de l'autre côté (choix du logiciel : DI et BH).

Avant d'établir vos états officiels, renseignez le RCCM et l'IFU dans les Paramètres.

![Capture 23 : Bilan](captures/23.png)

### 11.1 Notes annexes

La liste donne chaque note et son état : « Saisie », « Sans objet » ou « Non enregistrée ». Selon la note, vous remplissez un tableau (les cases encadrées se saisissent, les autres viennent de la balance) ou un texte. « Enregistrer » garde votre saisie ; « Sans objet » marque la note ; « Remplir la note » la rouvre.

![Capture 24 : Une note en tableau](captures/24.png)

### 11.2 Exporter les états

« Exporter » propose PDF ou Excel pour l'état affiché. Chaque édition reçoit un numéro et une date. Une saisie non enregistrée n'est pas dans le fichier : le logiciel le signale.

### 11.3 Système minimal de trésorerie

Le logiciel contient les écrans de ce système, mais **la création d'un dossier ne le propose pas** : un dossier neuf est toujours au « Système normal ». Aucun geste de cette version n'y mène, et ce chapitre ne peut pas être rejoué.

Pour un dossier qui est dans ce système, « États financiers » a les onglets « Bilan », « Compte de résultat », « Journal de trésorerie » et « Notes ». La ventilation classe par rubrique une écriture que ses comptes ne suffisent pas à classer : on saisit un montant par rubrique, puis « Enregistrer » ; « Retirer la ventilation » revient au classement par les seuls comptes. Une ventilation ne se modifie plus après la clôture de l'exercice. Le résultat reste « Non calculé » tant que deux éléments de sa formule officielle ne sont pas élucidés ; l'avis d'un comptable est attendu.

## 12. Paramètres

Les « Paramètres » comprennent « Entreprise », « Codes des journaux », « Utilisateurs », « Sauvegardes », « Journal d'audit » (administrateur seulement), « Navigation et affichage » et « À propos ». « Quitter les paramètres » revient à la page précédente.

- **Entreprise** : nom, forme juridique, adresse, RCCM, IFU, puis « Enregistrer ». Une valeur vide s'affiche « Non renseigné ». Pays, monnaie, système et exercice sont en lecture seule.
- **Codes des journaux** : « Code » et « Libellé du journal », puis « Enregistrer le journal » ; « Créer les journaux par défaut » ajoute ceux qui manquent. Les rôles « Administrateur » et « Comptable » le peuvent, même si l'écran ne nomme que l'administrateur.
- **Utilisateurs** : « Ajouter un utilisateur » (nom complet, identifiant, mot de passe, « Rôle »), « Modifier », « Enregistrer le rôle », « Désactiver », « Réactiver », « Changer le mot de passe ». Seul l'administrateur gère les comptes ; chacun peut changer son mot de passe. Le dernier administrateur actif ne peut pas être désactivé. Un compte désactivé ne se connecte plus ; ses écritures restent.
- **Navigation et affichage** : « Thème » (« Comme Windows », « Clair », « Sombre »), couleur et grain, « Barre latérale » ou « Bandeau en haut », « Animations ». Ces réglages sont propres au poste.

« Se déconnecter » ferme votre session.

![Capture 25 : Paramètres, Entreprise](captures/25.png)

![Capture 26 : Paramètres, Utilisateurs](captures/26.png)

### 12.1 Le journal d'audit

« Paramètres », « Journal d'audit », visible par le seul « Administrateur ». « Qui a fait quoi et quand, du plus récent au plus ancien. Rien ne s'y modifie ni ne s'y efface. » Les colonnes sont « Date et heure », « Utilisateur », « Action » et « Sur quoi ». Filtrez par « Utilisateur », par « Action » et par dates « Du » et « Au » (jj/mm/aaaa) ; « Effacer les filtres » les retire. La liste va par pages de 100 lignes : « Plus récentes », « Plus anciennes ». L'écran est en lecture seule : il n'exporte rien et ne lance aucune vérification.

![Capture 30 : Journal d'audit](captures/30.png)

## 13. Sauvegarder et restaurer

### 13.1 Sauvegarder

Le logiciel sauvegarde le dossier à la fermeture et au changement de dossier, dès qu'un compte s'est connecté, et garde les 10 dernières sauvegardes automatiques. « Sauvegarder maintenant », puis « Sauvegarder », en fait une à la demande ; celles-là ne sont pas retirées automatiquement. La sauvegarde à la demande est réservée aux rôles « Administrateur » et « Comptable ». Les sauvegardes sont des fichiers « .kcs », protégés par le mot de passe des sauvegardes.

Dans « Paramètres », « Sauvegardes », « Modifier » change le dossier et le mot de passe (rôles « Administrateur » et « Comptable »).

Gardez aussi une copie hors du bâtiment. L'article 24 de l'Acte uniforme impose de conserver les livres et les pièces justificatives pendant dix ans.

### 13.2 Restaurer

Restaurer remplace le dossier par l'état d'une sauvegarde. Depuis un dossier ouvert, seul l'administrateur le peut. Sans connexion, la restauration ne sert que si le dossier est absent du poste ou illisible.

1. « Restaurer une sauvegarde », puis « Dossier » ou « Fichier » pour trouver la sauvegarde.
2. Saisissez le « Mot de passe de la sauvegarde ».
3. « Restaurer » ouvre une confirmation qui dit ce qui sera perdu : le nombre d'écritures validées et de brouillards perdus, puis les autres changements faits depuis la sauvegarde (lettrages, clôtures, journaux, comptes, fiche, utilisateurs et mots de passe). Si ce poste n'a pas encore le dossier, elle dit que rien n'y est perdu. Si la base actuelle ne se lit pas, elle dit que ce qu'elle contient de plus ne peut pas être compté et qu'elle est mise de côté, pas effacée. Confirmez par « Restaurer », ou « Revenir ».

La sauvegarde est vérifiée avant de remplacer quoi que ce soit. L'ancien dossier est mis de côté, pas supprimé. Une sauvegarde d'un autre dossier est refusée. Après la restauration, connectez-vous avec un compte de cette sauvegarde.

![Capture 27 : Paramètres, Sauvegardes et restauration](captures/27.png)

