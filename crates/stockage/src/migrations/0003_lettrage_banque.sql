-- Schéma 3 : lettrage et rapprochement bancaire. Tables à part : aucune
-- écriture ni ligne validée n'est touchée. Rien ne se supprime ; un délettrage,
-- un dépointage ou un relevé annulé gardent leur trace.

CREATE TABLE lettrage (
    id INTEGER PRIMARY KEY,
    compte TEXT NOT NULL REFERENCES compte (numero)
        CHECK (substr(compte, 1, 2) IN ('40', '41')),
    cree_le TEXT NOT NULL,
    cree_par TEXT NOT NULL,
    annule_le TEXT,
    annule_par TEXT
) STRICT;

CREATE TABLE lettrage_ligne (
    lettrage INTEGER NOT NULL REFERENCES lettrage (id),
    ecriture INTEGER NOT NULL,
    ordre INTEGER NOT NULL,
    actif INTEGER NOT NULL CHECK (actif IN (0, 1)),
    PRIMARY KEY (lettrage, ecriture, ordre),
    FOREIGN KEY (ecriture, ordre) REFERENCES ligne (ecriture, ordre)
) STRICT, WITHOUT ROWID;

CREATE UNIQUE INDEX lettrage_ligne_active ON lettrage_ligne (ecriture, ordre) WHERE actif = 1;

CREATE TRIGGER lettrage_remplacement BEFORE INSERT ON lettrage
WHEN EXISTS (SELECT 1 FROM lettrage WHERE id = NEW.id) OR NEW.annule_le IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'lettrage déjà là'); END;

CREATE TRIGGER lettrage_modification BEFORE UPDATE ON lettrage
WHEN OLD.annule_le IS NOT NULL OR NEW.annule_le IS NULL OR NEW.id <> OLD.id
    OR NEW.compte <> OLD.compte OR NEW.cree_le <> OLD.cree_le OR NEW.cree_par <> OLD.cree_par
BEGIN SELECT RAISE(ABORT, 'un lettrage ne fait que s''annuler, une fois'); END;

CREATE TRIGGER lettrage_annulation AFTER UPDATE ON lettrage
BEGIN UPDATE lettrage_ligne SET actif = 0 WHERE lettrage = NEW.id; END;

CREATE TRIGGER lettrage_suppression BEFORE DELETE ON lettrage
BEGIN SELECT RAISE(ABORT, 'un lettrage ne se supprime pas'); END;

CREATE TRIGGER lettrage_ligne_insertion BEFORE INSERT ON lettrage_ligne
WHEN NEW.actif <> 1
    OR EXISTS (SELECT 1 FROM lettrage_ligne
               WHERE ecriture = NEW.ecriture AND ordre = NEW.ordre AND actif = 1)
    OR EXISTS (SELECT 1 FROM lettrage_ligne WHERE lettrage = NEW.lettrage
               AND ecriture = NEW.ecriture AND ordre = NEW.ordre)
    OR NOT EXISTS (SELECT 1 FROM lettrage t JOIN ligne l ON l.compte = t.compte
                   WHERE t.id = NEW.lettrage AND t.annule_le IS NULL
                       AND l.ecriture = NEW.ecriture AND l.ordre = NEW.ordre)
BEGIN SELECT RAISE(ABORT, 'ligne déjà lettrée, ou d''un autre compte'); END;

CREATE TRIGGER lettrage_ligne_modification BEFORE UPDATE ON lettrage_ligne
WHEN NEW.lettrage <> OLD.lettrage OR NEW.ecriture <> OLD.ecriture OR NEW.ordre <> OLD.ordre
    OR NEW.actif <> 0
    OR EXISTS (SELECT 1 FROM lettrage WHERE id = OLD.lettrage AND annule_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'une ligne lettrée se libère par le délettrage'); END;

CREATE TRIGGER lettrage_ligne_suppression BEFORE DELETE ON lettrage_ligne
BEGIN SELECT RAISE(ABORT, 'un lettrage ne se supprime pas'); END;

-- Fichier du relevé gardé ; l'empreinte ignore les fins de ligne.
CREATE TABLE releve (
    id INTEGER PRIMARY KEY,
    compte TEXT NOT NULL REFERENCES compte (numero) CHECK (substr(compte, 1, 1) = '5'),
    empreinte BLOB NOT NULL CHECK (length(empreinte) = 32),
    nom TEXT NOT NULL CHECK (trim(nom) <> ''),
    contenu BLOB NOT NULL,
    debut TEXT NOT NULL CHECK (debut IS date(debut)),
    fin TEXT NOT NULL CHECK (fin IS date(fin) AND fin >= debut),
    ouverture INTEGER NOT NULL,
    cloture INTEGER NOT NULL,
    importe_le TEXT NOT NULL,
    importe_par TEXT NOT NULL,
    annule_le TEXT,
    annule_par TEXT,
    nombre_lignes INTEGER NOT NULL CHECK (nombre_lignes > 0)
) STRICT;

CREATE UNIQUE INDEX releve_fichier ON releve (empreinte) WHERE annule_le IS NULL;

CREATE TRIGGER releve_insertion BEFORE INSERT ON releve
WHEN EXISTS (SELECT 1 FROM releve WHERE id = NEW.id
             OR (empreinte = NEW.empreinte AND annule_le IS NULL))
    OR NEW.annule_le IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'ce relevé est déjà importé'); END;

CREATE TRIGGER releve_modification BEFORE UPDATE ON releve
WHEN OLD.annule_le IS NOT NULL OR NEW.annule_le IS NULL OR NEW.id <> OLD.id
    OR NEW.compte <> OLD.compte OR NEW.empreinte <> OLD.empreinte OR NEW.nom <> OLD.nom
    OR NEW.contenu <> OLD.contenu OR NEW.debut <> OLD.debut OR NEW.fin <> OLD.fin
    OR NEW.ouverture <> OLD.ouverture OR NEW.cloture <> OLD.cloture
    OR NEW.importe_le <> OLD.importe_le OR NEW.importe_par <> OLD.importe_par
    OR NEW.nombre_lignes <> OLD.nombre_lignes
    OR EXISTS (SELECT 1 FROM pointage_element WHERE cote = 2 AND piece = OLD.id AND actif = 1)
    OR EXISTS (SELECT 1 FROM releve WHERE compte = OLD.compte AND annule_le IS NULL
               AND id > OLD.id)
BEGIN SELECT RAISE(ABORT, 'seul le dernier relevé, non pointé, s''annule'); END;

CREATE TRIGGER releve_suppression BEFORE DELETE ON releve
BEGIN SELECT RAISE(ABORT, 'un relevé ne se supprime pas'); END;

CREATE TABLE releve_ligne (
    releve INTEGER NOT NULL REFERENCES releve (id),
    ordre INTEGER NOT NULL CHECK (ordre >= 0),
    date TEXT NOT NULL CHECK (date IS date(date)),
    libelle TEXT NOT NULL,
    reference TEXT NOT NULL,
    montant INTEGER NOT NULL,
    PRIMARY KEY (releve, ordre)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER releve_ligne_insertion BEFORE INSERT ON releve_ligne
WHEN EXISTS (SELECT 1 FROM releve_ligne WHERE releve = NEW.releve AND ordre = NEW.ordre)
    OR (SELECT count(*) FROM releve_ligne WHERE releve = NEW.releve)
        >= (SELECT nombre_lignes FROM releve WHERE id = NEW.releve)
BEGIN SELECT RAISE(ABORT, 'ligne de relevé déjà là'); END;

CREATE TRIGGER releve_ligne_modification BEFORE UPDATE ON releve_ligne
BEGIN SELECT RAISE(ABORT, 'une ligne de relevé ne se modifie pas'); END;

CREATE TRIGGER releve_ligne_suppression BEFORE DELETE ON releve_ligne
BEGIN SELECT RAISE(ABORT, 'une ligne de relevé ne se supprime pas'); END;

CREATE TABLE pointage (
    id INTEGER PRIMARY KEY,
    compte TEXT NOT NULL REFERENCES compte (numero),
    cree_le TEXT NOT NULL,
    cree_par TEXT NOT NULL,
    annule_le TEXT,
    annule_par TEXT
) STRICT;

-- cote 1 : livres (piece = rang de l'écriture) ; cote 2 : relevé (piece = relevé).
CREATE TABLE pointage_element (
    pointage INTEGER NOT NULL REFERENCES pointage (id),
    cote INTEGER NOT NULL CHECK (cote IN (1, 2)),
    piece INTEGER NOT NULL,
    ordre INTEGER NOT NULL,
    actif INTEGER NOT NULL CHECK (actif IN (0, 1)),
    PRIMARY KEY (pointage, cote, piece, ordre)
) STRICT, WITHOUT ROWID;

CREATE UNIQUE INDEX pointage_element_actif ON pointage_element (cote, piece, ordre)
    WHERE actif = 1;

CREATE TRIGGER pointage_remplacement BEFORE INSERT ON pointage
WHEN EXISTS (SELECT 1 FROM pointage WHERE id = NEW.id) OR NEW.annule_le IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'pointage déjà là'); END;

CREATE TRIGGER pointage_modification BEFORE UPDATE ON pointage
WHEN OLD.annule_le IS NOT NULL OR NEW.annule_le IS NULL OR NEW.id <> OLD.id
    OR NEW.compte <> OLD.compte OR NEW.cree_le <> OLD.cree_le OR NEW.cree_par <> OLD.cree_par
BEGIN SELECT RAISE(ABORT, 'un pointage ne fait que s''annuler, une fois'); END;

CREATE TRIGGER pointage_annulation AFTER UPDATE ON pointage
BEGIN UPDATE pointage_element SET actif = 0 WHERE pointage = NEW.id; END;

CREATE TRIGGER pointage_suppression BEFORE DELETE ON pointage
BEGIN SELECT RAISE(ABORT, 'un pointage ne se supprime pas'); END;

CREATE TRIGGER pointage_element_insertion BEFORE INSERT ON pointage_element
WHEN NEW.actif <> 1
    OR EXISTS (SELECT 1 FROM pointage_element
               WHERE cote = NEW.cote AND piece = NEW.piece AND ordre = NEW.ordre AND actif = 1)
    OR EXISTS (SELECT 1 FROM pointage_element WHERE pointage = NEW.pointage
               AND cote = NEW.cote AND piece = NEW.piece AND ordre = NEW.ordre)
    OR NOT EXISTS (SELECT 1 FROM pointage p WHERE p.id = NEW.pointage AND p.annule_le IS NULL
        AND (NEW.cote = 1 AND EXISTS (SELECT 1 FROM ligne l
                 WHERE l.ecriture = NEW.piece AND l.ordre = NEW.ordre AND l.compte = p.compte)
          OR NEW.cote = 2 AND EXISTS (SELECT 1 FROM releve_ligne l JOIN releve r ON r.id = l.releve
                 WHERE l.releve = NEW.piece AND l.ordre = NEW.ordre AND r.compte = p.compte
                     AND r.annule_le IS NULL)))
BEGIN SELECT RAISE(ABORT, 'élément déjà pointé, absent ou d''un autre compte'); END;

CREATE TRIGGER pointage_element_modification BEFORE UPDATE ON pointage_element
WHEN NEW.pointage <> OLD.pointage OR NEW.cote <> OLD.cote OR NEW.piece <> OLD.piece
    OR NEW.ordre <> OLD.ordre OR NEW.actif <> 0
    OR EXISTS (SELECT 1 FROM pointage WHERE id = OLD.pointage AND annule_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'un élément pointé se libère par le dépointage'); END;

CREATE TRIGGER pointage_element_suppression BEFORE DELETE ON pointage_element
BEGIN SELECT RAISE(ABORT, 'un pointage ne se supprime pas'); END;
