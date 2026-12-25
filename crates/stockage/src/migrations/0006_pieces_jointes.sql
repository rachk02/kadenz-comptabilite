-- Schéma 6 : pièces justificatives jointes (article 17), gardées dans la base,
-- donc chiffrées et sauvegardées avec elle. Une pièce jointe est celle d'un
-- brouillard puis, à la validation, celle de l'écriture : dès lors elle ne se
-- modifie, ne se remplace ni ne se retire (conservation : article 24). Elle
-- n'entre pas dans la chaîne ; l'audit de la validation cite son empreinte.

CREATE TABLE piece_jointe (
    -- AUTOINCREMENT : l'audit cite ces numéros, aucun ne resert.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    brouillon INTEGER REFERENCES brouillon (id),
    ecriture INTEGER REFERENCES ecriture (rang),
    nom TEXT NOT NULL CHECK (trim(nom) <> ''),
    empreinte BLOB NOT NULL CHECK (length(empreinte) = 32),
    taille INTEGER NOT NULL CHECK (taille BETWEEN 1 AND 5242880),
    ajoutee_le TEXT NOT NULL,
    ajoutee_par TEXT NOT NULL,
    contenu BLOB NOT NULL CHECK (length(contenu) = taille),
    CHECK ((brouillon IS NULL) <> (ecriture IS NULL))
) STRICT;

CREATE INDEX piece_jointe_brouillon ON piece_jointe (brouillon);
CREATE INDEX piece_jointe_ecriture ON piece_jointe (ecriture);

CREATE TRIGGER piece_jointe_ajout BEFORE INSERT ON piece_jointe
WHEN NEW.ecriture IS NOT NULL OR EXISTS (SELECT 1 FROM piece_jointe WHERE id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'une pièce se joint à un brouillard'); END;

-- Le seul changement permis : du brouillard à l'écriture qui vient d'être
-- validée depuis lui (l'audit de cette validation vient d'être écrit, le
-- brouillard existe encore), la pièce restant la même.
CREATE TRIGGER piece_jointe_modification BEFORE UPDATE ON piece_jointe
WHEN OLD.ecriture IS NOT NULL
    OR NEW.ecriture IS NOT (SELECT rang FROM chaine)
    OR NOT EXISTS (SELECT 1 FROM brouillon WHERE id = OLD.brouillon)
    OR NOT EXISTS (
        SELECT 1 FROM audit
        WHERE entite = 'brouillon' AND action = 'validation'
            AND entite_id = CAST(OLD.brouillon AS TEXT)
            AND json_extract(apres, '$.rang') = NEW.ecriture)
    OR NEW.id IS NOT OLD.id OR NEW.nom IS NOT OLD.nom
    OR NEW.empreinte IS NOT OLD.empreinte OR NEW.contenu IS NOT OLD.contenu
    OR NEW.ajoutee_le IS NOT OLD.ajoutee_le OR NEW.ajoutee_par IS NOT OLD.ajoutee_par
BEGIN SELECT RAISE(ABORT, 'une pièce jointe ne se modifie pas'); END;

CREATE TRIGGER piece_jointe_suppression BEFORE DELETE ON piece_jointe
WHEN OLD.ecriture IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'la pièce d''une écriture validée ne se retire pas'); END;
