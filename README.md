# Kadenz Comptabilité

Logiciel de comptabilité de la suite Kadenz. C'est une application à part, distincte de Kadenz (gestion commerciale), avec sa propre licence et ses propres versions.

## État

Dépôt créé le 2026-12-24. Cahier des charges au stade de proposition. Le périmètre de la première version, le premier pays visé, le langage, l'interface, le nom commercial et la licence restent à décider : il n'y a pas encore de code.

## Point de départ

Dans Kadenz, la comptabilité se limite aujourd'hui à l'export SYSCOHADA : journal des ventes, journal des encaissements, état de la TVA collectée et clôture mensuelle. La proposition, à valider, va jusqu'à la comptabilité générale complète décrite par l'Acte uniforme OHADA : livre-journal, grand-livre, balance, livre d'inventaire et états financiers. Le périmètre proposé, article par article, est dans le cahier des charges.

## Documents

| Document | Contenu |
| --- | --- |
| [Cahier des charges](docs/cahier-des-charges.md) | Décisions, héritage de Kadenz à confirmer, périmètre proposé, questions ouvertes, ressources |
| [Sources officielles](docs/sources-officielles.md) | Acte uniforme et SYSCOHADA révisé (liens officiels et PDF dans docs/sources), articles relevés, comptes connus, ce qui reste à réunir |
| [Export SYSCOHADA de Kadenz](docs/reference-kadenz/spec-export-syscohada.md) | Copie figée de la spécification de Kadenz |
| [Chapitre Comptabilité du manuel de Kadenz](docs/reference-kadenz/manuel-09-comptabilite.md) | Copie figée, avec les captures des écrans |
| [Extraits des cahiers de Kadenz](docs/reference-kadenz/extraits-cahiers-kadenz.md) | Passages sur la comptabilité, repris mot pour mot |
| [Code comptable de Kadenz](docs/reference-kadenz/code/) | Copie figée : ventilation par nature, stockage et ses tests, migration des tables, écran et logique de la rubrique Comptabilité |

## Règles

Aucune règle comptable ou fiscale n'entre dans le code sans un article ou une page des textes officiels, ou l'avis d'un comptable.
