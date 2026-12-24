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
| app/ui/navigation.slint, reglages.slint, fenetre-principale.slint | mêmes chemins | menu comptable, deux rubriques, sans compte ni serveur |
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
| app/ui/navigation.slint | app/ui/navigation.slint | menu à 13 entrées, onglets par page, pied, zone de défilement élargie |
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
| ui/accueil.slint | ui/assistant.slint, ui/connexion.slint | licence, taux et restauration retirés ; choix du dossier ajouté |
| ui/composants.slint (Apparition, Glissement) | ui/composants.slint | état de départ posé après la première image, écart accepté |
| ui/reglages.slint (Sauvegardes, Se déconnecter) | ui/sauvegardes.slint, ui/reglages.slint | sans restauration ni tableau |
| src (sauvegarde à la fermeture) | src/sauvegardes.rs | étendue au changement de dossier |
| icônes entreprise, utilisateurs, sauvegardes, déconnexion | mêmes chemins | tels quels |
