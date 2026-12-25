-- Schéma 4 : fiches des clients et fournisseurs (champs repris de Kadenz) et
-- comptes 40 et 41 rattachés. Aucune écriture n'est touchée. Une fiche se
-- désactive et ne se supprime pas ; un compte appartient à une fiche au plus.

CREATE TABLE tiers (
    id INTEGER PRIMARY KEY,
    nom TEXT NOT NULL CHECK (trim(nom) <> ''),
    type TEXT NOT NULL CHECK (type IN ('client', 'fournisseur', 'les_deux')),
    adresse TEXT NOT NULL,
    telephone TEXT NOT NULL,
    localisation TEXT NOT NULL,
    ifu TEXT NOT NULL,
    rccm TEXT NOT NULL,
    regime_imposition TEXT NOT NULL,
    actif INTEGER NOT NULL CHECK (actif IN (0, 1))
) STRICT;

CREATE TRIGGER tiers_suppression BEFORE DELETE ON tiers
BEGIN SELECT RAISE(ABORT, 'un tiers se désactive, il ne se supprime pas'); END;

CREATE TABLE tiers_compte (
    compte TEXT PRIMARY KEY REFERENCES compte (numero)
        CHECK (substr(compte, 1, 2) IN ('40', '41')),
    tiers INTEGER NOT NULL REFERENCES tiers (id)
) STRICT, WITHOUT ROWID;
