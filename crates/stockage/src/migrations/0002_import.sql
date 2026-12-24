-- Schéma 2 : fichiers importés, gardés comme pièces probantes avec leur
-- empreinte (article 22). Ajout seul, comme les autres tables protégées.

CREATE TABLE import_lot (
    id INTEGER PRIMARY KEY,
    empreinte BLOB NOT NULL UNIQUE CHECK (length(empreinte) = 32),
    nom TEXT NOT NULL CHECK (trim(nom) <> ''),
    contenu BLOB NOT NULL,
    importe_le TEXT NOT NULL,
    importe_par TEXT NOT NULL,
    -- Les écritures du fichier : rangs consécutifs de la chaîne.
    premier_rang INTEGER NOT NULL CHECK (premier_rang > 0),
    ecritures INTEGER NOT NULL CHECK (ecritures > 0)
) STRICT;

CREATE TRIGGER import_lot_remplacement BEFORE INSERT ON import_lot
WHEN EXISTS (SELECT 1 FROM import_lot WHERE id = NEW.id OR empreinte = NEW.empreinte)
BEGIN SELECT RAISE(ABORT, 'ce fichier est déjà importé'); END;

CREATE TRIGGER import_lot_modification BEFORE UPDATE ON import_lot
BEGIN SELECT RAISE(ABORT, 'une pièce importée ne se modifie pas'); END;

CREATE TRIGGER import_lot_suppression BEFORE DELETE ON import_lot
BEGIN SELECT RAISE(ABORT, 'une pièce importée ne se supprime pas'); END;

-- Recherche d'une pièce déjà enregistrée, à chaque import.
CREATE INDEX ecriture_piece ON ecriture (reference_piece, journal, date_valeur);
