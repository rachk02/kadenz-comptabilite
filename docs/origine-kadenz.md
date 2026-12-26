# Origine des copies venues de Kadenz

Chaque fichier copié de Kadenz est inscrit ici : fichier d’origine, commit, ce qui a changé. Kadenz de référence : version 0.5.0, commit 8afeb41.

| Fichier ici | Fichier d’origine | Commit | Ce qui a changé |
| --- | --- | --- | --- |
| Cargo.toml (versions, profils) | Cargo.toml | 8afeb41 | versions reprises ; crates propres à ce produit |
| Cargo.lock | Cargo.lock | 8afeb41 | copié puis réduit aux dépendances utilisées |
| .github/workflows/ci.yml | .github/workflows/ci.yml | 8afeb41 | branches atelier, contrôle des fichiers interdits |

Copies du domaine et de la coque (commit d’origine 8afeb41, chemins sous crates/ de Kadenz).

| Fichier ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| domaine/src/message.rs | domaine/src/message.rs | commentaire d’en-tête |
| app/ui/barre-fenetre.slint, reglage.slint, vignettes.slint, grains, icônes | mêmes chemins | tels quels |
| app/ui/polices (Inter, Space Grotesk, licences OFL) | mêmes chemins | tels quels |
| app/ui/icones/kadenz-icone.svg, kadenz-64.png, compta.ico | mêmes chemins, kadenz.ico | tels quels, provisoires |
| app/ui/composants.slint | app/ui/composants.slint | polices à part ; licence, droits, serveur, marque et états commerciaux retirés |
| app/ui/navigation.slint, reglages.slint, fenetre-principale.slint | mêmes chemins | menu comptable, sans compte ni serveur ; rubriques Entreprise, Codes des journaux, Utilisateurs, Sauvegardes, Navigation et À propos |
| app/src/theme.rs | app/src/theme.rs | réglage par poste, sans compte |
| app/src/barre_fenetre.rs | app/src/barre_fenetre.rs, apercu.rs | poignée de fenêtre déplacée ici |
| app/src/instance.rs, diagnostic.rs, essai_ecran.rs | mêmes chemins | noms et variables propres à ce produit |
| app/src/main.rs, donnees.rs | app/src/main.rs | réécrits sur le modèle |
| app/build.rs | app/build.rs | polices à la compilation, sans traductions |
| app/outils/icones.py | scripts/icones.py | liste réduite, texte de licence corrigé |

Design de la coque (commit d’origine 8afeb41).

| Fichier ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| app/ui/icones/menu (tableau-de-bord, parametres, tiers), app/ui/icones/etat/relie.svg | mêmes chemins | tels quels |
| app/ui/navigation.slint | app/ui/navigation.slint | menu à 13 entrées à la reprise (entrée Import de Kadenz ajoutée ensuite, commit 8772e12), onglets par page, pied, zone de défilement élargie |
| app/ui/composants.slint | app/ui/composants.slint | jetons de taille de texte, d’ombre et de filet, à valeurs égales |
| app/src/essai_ecran.rs | app/src/essai_ecran.rs | rafales, dessins lents, page de départ, pied fictif |

Stockage (commit d’origine 8afeb41).

| Fichier ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| vendor/libsqlite3-sys | vendor/libsqlite3-sys | tel quel |
| stockage/src/chiffrement.rs | stockage/src/chiffrement.rs | noms du produit ; sans portée machine ni conversion d’une base en clair |
| stockage/src/audit.rs | stockage/src/audit.rs | auteur par identifiant, entité en texte, lecture par tranches |
| stockage/src/base.rs | stockage/src/lib.rs | mécanisme des migrations ; schéma neuf, contrôle de conformité |
| stockage/src/comptes.rs | stockage/src/comptes.rs | quatre rôles, sans préférences d’affichage |
| stockage/src/droits.rs | domaine/src/role.rs, stockage/src/droits.rs | rôles et droits comptables, matrice fixe |
| stockage/src/sauvegarde.rs | stockage/src/sauvegarde.rs, lib.rs | un dossier par entreprise, extension .kcs, chaîne vérifiée avant l’échange, annulable |

Premier lancement, connexion et sauvegardes (commit d’origine 8afeb41, chemins sous crates/app).

| Fichier ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| ui/accueil.slint | ui/assistant.slint, ui/connexion.slint | licence, taux et restauration retirés ; choix du dossier ajouté ; restauration ajoutée ensuite (restauration.slint, commit 6055a31) |
| ui/composants.slint (Apparition, Glissement) | ui/composants.slint | état de départ posé après la première image, écart accepté |
| ui/reglages.slint (Sauvegardes, Se déconnecter) | ui/sauvegardes.slint, ui/reglages.slint | sans restauration ni tableau à la reprise ; restauration ajoutée ensuite |
| src (sauvegarde à la fermeture) | src/sauvegardes.rs | étendue au changement de dossier |
| icônes entreprise, utilisateurs, sauvegardes, déconnexion | mêmes chemins | tels quels |

## Écrans et fichiers venus ensuite

Comparaison avec la copie de Kadenz au commit 8afeb41 (chemins sous crates/app, sauf mention). « Propre » : écrit pour ce produit, sans fichier d’origine, avec les composants communs.

| Fichier ou élément ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| ui/completion.slint | ui/completion.slint | icône retirée ; Entrée sans proposition passe à la suite ; ouverture au focus seulement sur demande ; liste au-dessus du champ possible ; raccourcis transmis à l’écran ; fonction saisir ; ombre tirée du thème |
| ui/liste-deroulante.slint | ui/liste-deroulante.slint | identique |
| Confirmation, dans ui/composants.slint | ui/composants.slint | propriété prudent ajoutée ici : pour un geste sans retour, le clavier commence sur « Revenir » |
| Menu « Autres actions » (« … ») du brouillard, ui/saisie.slint | ui/factures.slint | même bouton et même largeur (250 px) ; sans animation d’ouverture ni sens de droite à gauche, entrées sans icône, ombre tirée du thème |
| ui/livres.slint (tableau) | ui/tableau.slint | hauteurs, filets, survol et clavier repris ; lignes servies par tranches, ligne de totaux fixe |
| ui/restauration.slint | ui/sauvegardes.slint | gestes et mots repris ; liste, mot de passe, confirmation et champ « Parcourir » écrits ici |
| Boîtes « Parcourir » (rfd) | Cargo.toml | rfd 0.18.0 sans fonctions par défaut, comme Kadenz |
| ui/tiers.slint (Clients et fournisseurs) | ui/referentiels.slint (Tiers) | champs de la fiche repris (nom, type, adresse, téléphone, localisation, IFU, RCCM, régime d’imposition) ; fiche à droite ; comptes 40 et 41, solde et écritures ajoutés |
| ui/lettrage.slint (Lettrage et balance âgée) | aucun | propre |
| ui/banque.slint (Banque) | aucun | propre ; relevé CSV ou Excel |
| ui/cloture.slint (Clôture) | ui/stock.slint | seuls les onglets suivent Stock ; le reste est propre |
| ui/tva.slint (TVA) | aucun | propre |
| ui/import-kadenz.slint et crates/import | aucun | propre ; le format lu est celui de l’export décrit dans docs/reference-kadenz/spec-export-syscohada.md, section 4.8 |
| ZoneTexte, dans ui/composants.slint | ui/composants.slint | TextEdit du style standard remplacé par un TextInput dans un défilement : le cadre de saisie active est marqué sur ses quatre côtés (le champ standard le marque d’un seul côté) ; le curseur reste en vue |
| Volet des questions « à répartir », ui/etats.slint | ui/imprimer.slint | seule l’animation de hauteur au dépliage suit le choix « Choisies » ; le reste est propre |

Polices des éditions (crates/editions). Comme l’application, les PDF prennent ABC Diatype à la compilation dans une copie voisine de Kadenz (ou dans KADENZ_POLICES), sinon Inter de app/ui/polices ; aucun fichier ABC Diatype n’est dans le dépôt. La police de secours editions/polices/Inter-Regular.ttf, employée quand la police principale n’a pas tous les caractères d’une ligne, ne vient pas de Kadenz : elle est identique octet pour octet à celle de la bibliothèque cosmic-text 0.19.0 (licence OFL, editions/polices/OFL-Inter.txt).

Installateur de développement.

| Fichier ici | Fichier d’origine | Ce qui a changé |
| --- | --- | --- |
| installateur/KadenzComptabilite.wxs, KadenzComptabiliteSetup.wxs, construire.ps1, theme/compta.thm et compta.wxl | installateur/ : Kadenz.wxs, KadenzSetup.wxs, construire.ps1, theme/kadenz.thm et kadenz.wxl (Kadenz, commit 9617678) | adaptés |
