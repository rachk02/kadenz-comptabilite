-- Schéma 5 : modèles d'écritures. Un modèle ne passe aucune écriture : il
-- remplit la saisie. Ni journal ni comptes ne sont liés par clé, pour qu'un
-- modèle n'empêche pas de supprimer un compte jamais mouvementé ; ils sont
-- contrôlés quand le modèle s'applique et à la validation.

CREATE TABLE modele_ecriture (
    id INTEGER PRIMARY KEY,
    nom TEXT NOT NULL UNIQUE CHECK (trim(nom) <> ''),
    journal TEXT NOT NULL,
    libelle TEXT NOT NULL,
    origine TEXT NOT NULL
) STRICT;

CREATE TABLE modele_ligne (
    modele INTEGER NOT NULL REFERENCES modele_ecriture (id),
    ordre INTEGER NOT NULL,
    compte TEXT NOT NULL,
    sens INTEGER NOT NULL CHECK (sens IN (1, 2)),
    montant INTEGER NOT NULL CHECK (montant > 0),
    PRIMARY KEY (modele, ordre)
) STRICT, WITHOUT ROWID;
