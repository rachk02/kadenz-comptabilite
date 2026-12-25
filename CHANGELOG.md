# Changements

## En préparation

- Créez le dossier de votre entreprise au premier lancement, puis connectez-vous. Quatre rôles : administrateur, comptable, saisie et consultation.
- Saisissez vos écritures au clavier, gardez-les au brouillard, puis validez-les. Une écriture validée ne se modifie plus.
- Consultez les journaux, le grand-livre et la balance, recherchez une écriture et exportez en PDF, Excel ou CSV.
- Gérez les fiches de vos clients et fournisseurs.
- Lettrez leurs comptes et lisez la balance âgée.
- Rapprochez vos comptes de banque avec vos relevés au format CSV ou Excel.
- Clôturez vos mois et vos exercices, avec des contrôles avant chaque clôture et le report des à-nouveaux.
- Préparez la TVA : un état préparatoire, avec le détail de chaque montant. Ce n'est pas une déclaration.
- Reprenez le journal exporté par Kadenz, avec un aperçu avant tout enregistrement.
- Sauvegardez vos données et restaurez une sauvegarde.

### Technique

- Espace de travail Rust (domaine, plan, stockage, application, éditions, états, import, essais), intégration continue.
- Comptabilité : plan SYSCOHADA, règles des écritures, dossiers chiffrés et sauvegardes.
- Application : fenêtre, menu et thème au design de Kadenz.
- Stockage chiffré avec écritures validées irréversibles ; migrations 2 (import), 3 (lettrage et rapprochement) et 4 (tiers).
- Calculs du bilan, du compte de résultat et du flux de trésorerie écrits ; leur écran n'est pas encore là.
- Les pages États financiers et Tableau de bord sont des pages d'attente.
