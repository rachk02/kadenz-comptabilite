-- Schéma 1 (docs/spec-donnees.md). Une migration publiée ne change plus.
--
-- Un remplacement (INSERT OR REPLACE) supprime sans passer par les déclencheurs
-- de suppression quand recursive_triggers est coupé : chaque table protégée
-- refuse donc dès l'insertion une clé déjà prise.

CREATE TABLE dossier (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    identifiant TEXT NOT NULL,
    raison_sociale TEXT NOT NULL CHECK (trim(raison_sociale) <> ''),
    forme_juridique TEXT NOT NULL,
    adresse TEXT NOT NULL,
    immatriculation TEXT NOT NULL,
    numero_fiscal TEXT NOT NULL,
    pays_code TEXT NOT NULL,
    pays_nom TEXT NOT NULL,
    monnaie_code TEXT NOT NULL,
    monnaie_symbole TEXT NOT NULL,
    systeme TEXT NOT NULL CHECK (systeme IN ('normal', 'minimal')),
    date_creation TEXT NOT NULL
) STRICT;

CREATE TRIGGER dossier_une_fois BEFORE INSERT ON dossier
WHEN EXISTS (SELECT 1 FROM dossier)
BEGIN SELECT RAISE(ABORT, 'le dossier existe déjà'); END;

CREATE TRIGGER dossier_identite BEFORE UPDATE ON dossier
WHEN NEW.id <> OLD.id OR NEW.identifiant <> OLD.identifiant
    OR ((NEW.monnaie_code <> OLD.monnaie_code OR NEW.pays_code <> OLD.pays_code)
        AND EXISTS (SELECT 1 FROM ecriture))
BEGIN SELECT RAISE(ABORT, 'identité, pays et monnaie du dossier sont fixés'); END;

CREATE TRIGGER dossier_suppression BEFORE DELETE ON dossier
BEGIN SELECT RAISE(ABORT, 'le dossier ne se supprime pas'); END;

CREATE TABLE utilisateur (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    nom_complet TEXT NOT NULL,
    identifiant TEXT NOT NULL UNIQUE COLLATE NOCASE,
    mot_de_passe_hache TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('administrateur', 'comptable', 'saisie', 'consultation')),
    actif INTEGER NOT NULL CHECK (actif IN (0, 1)),
    date_creation TEXT NOT NULL
) STRICT;

CREATE TABLE parametre (
    cle TEXT PRIMARY KEY,
    valeur TEXT NOT NULL CHECK (json_valid(valeur))
) STRICT;

CREATE TABLE exercice (
    code TEXT PRIMARY KEY,
    debut TEXT NOT NULL CHECK (debut IS date(debut)),
    fin TEXT NOT NULL CHECK (fin IS date(fin) AND fin >= debut)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER exercice_remplacement BEFORE INSERT ON exercice
WHEN EXISTS (SELECT 1 FROM exercice WHERE code = NEW.code)
    OR EXISTS (SELECT 1 FROM exercice WHERE debut <= NEW.fin AND fin >= NEW.debut)
BEGIN SELECT RAISE(ABORT, 'cet exercice existe déjà ou en chevauche un autre'); END;

CREATE TRIGGER exercice_modification BEFORE UPDATE ON exercice
BEGIN SELECT RAISE(ABORT, 'un exercice ne se modifie pas'); END;

CREATE TRIGGER exercice_suppression BEFORE DELETE ON exercice
BEGIN SELECT RAISE(ABORT, 'un exercice ne se supprime pas'); END;

CREATE TABLE periode (
    debut TEXT PRIMARY KEY CHECK (debut IS date(debut)),
    exercice TEXT NOT NULL REFERENCES exercice (code),
    fin TEXT NOT NULL CHECK (fin IS date(fin) AND fin >= debut),
    close_le TEXT,
    close_par TEXT,
    CHECK ((close_le IS NULL) = (close_par IS NULL)),
    -- Une période se clôt après son dernier jour.
    CHECK (close_le IS NULL OR substr(close_le, 1, 10) > fin)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER periode_insertion BEFORE INSERT ON periode
WHEN NEW.close_le IS NOT NULL
    OR EXISTS (SELECT 1 FROM periode WHERE debut <= NEW.fin AND fin >= NEW.debut)
    OR NOT EXISTS (SELECT 1 FROM exercice
                   WHERE code = NEW.exercice AND debut <= NEW.debut AND fin >= NEW.fin)
    OR EXISTS (SELECT 1 FROM periode WHERE debut >= NEW.debut AND close_le IS NOT NULL)
BEGIN SELECT RAISE(ABORT, 'période refusée : close, chevauchante ou hors de l''exercice'); END;

CREATE TRIGGER periode_cloture BEFORE UPDATE ON periode
WHEN OLD.close_le IS NOT NULL OR NEW.close_le IS NULL
    OR NEW.debut <> OLD.debut OR NEW.fin <> OLD.fin OR NEW.exercice <> OLD.exercice
    OR EXISTS (SELECT 1 FROM periode WHERE debut < OLD.debut AND close_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'une période se clôt dans l''ordre, une fois, sans autre changement'); END;

CREATE TRIGGER periode_suppression BEFORE DELETE ON periode
BEGIN SELECT RAISE(ABORT, 'une période ne se supprime pas'); END;

CREATE TABLE compte (
    numero TEXT PRIMARY KEY
        CHECK (length(numero) >= 2 AND numero NOT GLOB '*[^0-9]*' AND substr(numero, 1, 1) <> '0'),
    libelle TEXT NOT NULL CHECK (trim(libelle) <> ''),
    officiel INTEGER NOT NULL CHECK (officiel IN (0, 1)),
    ferme INTEGER NOT NULL CHECK (ferme IN (0, 1))
) STRICT, WITHOUT ROWID;

-- Le plan officiel se copie avant la fiche du dossier, jamais après.
CREATE TRIGGER compte_insertion BEFORE INSERT ON compte
WHEN EXISTS (SELECT 1 FROM compte WHERE numero = NEW.numero)
    OR (NEW.officiel = 1 AND EXISTS (SELECT 1 FROM dossier))
BEGIN SELECT RAISE(ABORT, 'compte déjà là, ou ajout au plan officiel'); END;

CREATE TRIGGER compte_modification BEFORE UPDATE ON compte
WHEN NEW.numero <> OLD.numero OR NEW.officiel <> OLD.officiel
    OR (OLD.officiel = 1 AND NEW.libelle <> OLD.libelle)
BEGIN SELECT RAISE(ABORT, 'un compte du plan officiel ou un numéro ne se modifie pas'); END;

CREATE TRIGGER compte_suppression BEFORE DELETE ON compte
WHEN OLD.officiel = 1 OR EXISTS (SELECT 1 FROM ligne WHERE compte = OLD.numero)
BEGIN SELECT RAISE(ABORT, 'un compte officiel ou mouvementé ne se supprime pas'); END;

CREATE TABLE journal (
    code TEXT PRIMARY KEY CHECK (trim(code) <> ''),
    libelle TEXT NOT NULL CHECK (trim(libelle) <> '')
) STRICT, WITHOUT ROWID;

CREATE TRIGGER journal_remplacement BEFORE INSERT ON journal
WHEN EXISTS (SELECT 1 FROM journal WHERE code = NEW.code)
BEGIN SELECT RAISE(ABORT, 'ce journal existe déjà'); END;

CREATE TRIGGER journal_code BEFORE UPDATE ON journal
WHEN NEW.code <> OLD.code
BEGIN SELECT RAISE(ABORT, 'le code d''un journal ne change pas'); END;

CREATE TRIGGER journal_suppression BEFORE DELETE ON journal
WHEN EXISTS (SELECT 1 FROM ecriture WHERE journal = OLD.code)
BEGIN SELECT RAISE(ABORT, 'un journal mouvementé ne se supprime pas'); END;

CREATE TABLE brouillon (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    contenu TEXT NOT NULL CHECK (json_valid(contenu)),
    cree_par TEXT NOT NULL,
    modifie_le TEXT NOT NULL
) STRICT;

-- Écritures validées seulement : les brouillards ont leur table.
CREATE TABLE ecriture (
    rang INTEGER PRIMARY KEY CHECK (rang > 0),
    exercice TEXT NOT NULL REFERENCES exercice (code),
    journal TEXT NOT NULL REFERENCES journal (code),
    numero INTEGER NOT NULL CHECK (numero > 0),
    date_valeur TEXT NOT NULL CHECK (date_valeur IS date(date_valeur)),
    date_enregistrement TEXT NOT NULL
        CHECK (date_enregistrement IS date(date_enregistrement)
            AND date_enregistrement >= date_valeur),
    reference_piece TEXT NOT NULL CHECK (trim(reference_piece) <> ''),
    libelle TEXT NOT NULL CHECK (trim(libelle) <> ''),
    origine TEXT NOT NULL CHECK (trim(origine) <> ''),
    auteur TEXT NOT NULL CHECK (trim(auteur) <> ''),
    nombre_lignes INTEGER NOT NULL CHECK (nombre_lignes >= 2),
    total_debit INTEGER NOT NULL,
    total_credit INTEGER NOT NULL CHECK (total_credit = total_debit),
    empreinte BLOB NOT NULL CHECK (length(empreinte) = 32),
    UNIQUE (exercice, journal, numero)
) STRICT;

CREATE INDEX ecriture_date ON ecriture (date_enregistrement, date_valeur, rang);
CREATE INDEX ecriture_journal ON ecriture (journal, date_enregistrement, date_valeur, rang);

CREATE TABLE ligne (
    ecriture INTEGER NOT NULL REFERENCES ecriture (rang) DEFERRABLE INITIALLY DEFERRED,
    ordre INTEGER NOT NULL,
    compte TEXT NOT NULL REFERENCES compte (numero),
    sens INTEGER NOT NULL CHECK (sens IN (1, 2)),
    montant INTEGER NOT NULL,
    corrige_numero INTEGER,
    -- Un montant négatif n'existe que dans une correction (article 20).
    CHECK ((corrige_numero IS NULL AND montant > 0)
        OR (corrige_numero IS NOT NULL AND montant < 0)),
    PRIMARY KEY (ecriture, ordre)
) STRICT, WITHOUT ROWID;

CREATE INDEX ligne_compte ON ligne (compte, sens, montant);

-- L'en-tête est le sceau : il arrive après ses lignes et les vérifie.
CREATE TRIGGER ecriture_rang BEFORE INSERT ON ecriture
WHEN NEW.rang IS NOT (SELECT rang FROM chaine) + 1
BEGIN SELECT RAISE(ABORT, 'rang qui ne suit pas la tête de chaîne'); END;

CREATE TRIGGER ecriture_numero BEFORE INSERT ON ecriture
WHEN NEW.numero IS NOT (
    SELECT coalesce(max(numero), 0) + 1 FROM ecriture
    WHERE exercice = NEW.exercice AND journal = NEW.journal)
BEGIN SELECT RAISE(ABORT, 'numéro en double ou à trou'); END;

CREATE TRIGGER ecriture_periode BEFORE INSERT ON ecriture
WHEN NOT EXISTS (
    SELECT 1 FROM periode WHERE exercice = NEW.exercice AND close_le IS NULL
        AND NEW.date_enregistrement BETWEEN debut AND fin)
BEGIN SELECT RAISE(ABORT, 'aucune période ouverte à la date d''enregistrement'); END;

CREATE TRIGGER ecriture_equilibre BEFORE INSERT ON ecriture
WHEN NEW.total_debit IS NOT NEW.total_credit
    OR (SELECT count(*) <> NEW.nombre_lignes
          OR count(DISTINCT compte) < 2
          OR coalesce(sum(iif(sens = 1, montant, 0)), 0) <> NEW.total_debit
          OR coalesce(sum(iif(sens = 2, montant, 0)), 0) <> NEW.total_credit
      FROM ligne WHERE ecriture = NEW.rang)
BEGIN SELECT RAISE(ABORT, 'lignes incomplètes ou écriture déséquilibrée'); END;

-- compta_service() n'existe que sur les connexions du logiciel : une écriture
-- ne s'insère pas depuis un autre outil, qui ne sait pas calculer l'empreinte.
CREATE TRIGGER ecriture_par_le_service BEFORE INSERT ON ecriture
WHEN compta_service() IS NOT 1
BEGIN SELECT RAISE(ABORT, 'une écriture s''insère par le logiciel'); END;

CREATE TRIGGER ecriture_tete AFTER INSERT ON ecriture
BEGIN UPDATE chaine SET rang = NEW.rang, empreinte = NEW.empreinte; END;

CREATE TRIGGER ecriture_modification BEFORE UPDATE ON ecriture
BEGIN SELECT RAISE(ABORT, 'une écriture validée ne se modifie pas'); END;

CREATE TRIGGER ecriture_suppression BEFORE DELETE ON ecriture
BEGIN SELECT RAISE(ABORT, 'une écriture validée ne se supprime pas'); END;

CREATE TRIGGER ligne_scellee BEFORE INSERT ON ligne
WHEN EXISTS (SELECT 1 FROM ecriture WHERE rang = NEW.ecriture)
    OR EXISTS (SELECT 1 FROM ligne WHERE ecriture = NEW.ecriture AND ordre = NEW.ordre)
BEGIN SELECT RAISE(ABORT, 'aucune ligne ne s''ajoute à une écriture validée'); END;

-- Une correction reprend les comptes corrigés, même fermés ou subdivisés depuis.
CREATE TRIGGER ligne_compte_de_detail BEFORE INSERT ON ligne
WHEN NEW.corrige_numero IS NULL AND (
    NOT EXISTS (SELECT 1 FROM compte WHERE numero = NEW.compte AND ferme = 0)
    OR EXISTS (SELECT 1 FROM compte WHERE numero > NEW.compte AND numero < NEW.compte || ':'))
BEGIN SELECT RAISE(ABORT, 'compte absent, fermé ou subdivisé'); END;

CREATE TRIGGER ligne_modification BEFORE UPDATE ON ligne
BEGIN SELECT RAISE(ABORT, 'une ligne validée ne se modifie pas'); END;

CREATE TRIGGER ligne_suppression BEFORE DELETE ON ligne
BEGIN SELECT RAISE(ABORT, 'une ligne validée ne se supprime pas'); END;

CREATE TABLE chaine (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    rang INTEGER NOT NULL,
    empreinte BLOB NOT NULL CHECK (length(empreinte) = 32)
) STRICT;

INSERT INTO chaine VALUES (1, 0, zeroblob(32));

CREATE TRIGGER chaine_une_seule BEFORE INSERT ON chaine
WHEN EXISTS (SELECT 1 FROM chaine)
BEGIN SELECT RAISE(ABORT, 'la tête de chaîne est unique'); END;

CREATE TRIGGER chaine_avance BEFORE UPDATE ON chaine
WHEN NEW.id <> 1 OR NEW.rang IS NOT OLD.rang + 1
    OR NOT EXISTS (SELECT 1 FROM ecriture WHERE rang = NEW.rang AND empreinte = NEW.empreinte)
BEGIN SELECT RAISE(ABORT, 'la tête de chaîne ne fait qu''avancer'); END;

CREATE TRIGGER chaine_suppression BEFORE DELETE ON chaine
BEGIN SELECT RAISE(ABORT, 'la tête de chaîne ne se supprime pas'); END;

CREATE TABLE audit (
    -- Sans AUTOINCREMENT : la suite ne dépend pas d'un compteur modifiable.
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    utilisateur TEXT NOT NULL,
    entite TEXT NOT NULL,
    entite_id TEXT NOT NULL,
    action TEXT NOT NULL,
    avant TEXT,
    apres TEXT
) STRICT;

CREATE TRIGGER audit_remplacement BEFORE INSERT ON audit
WHEN NEW.id > 0 AND EXISTS (SELECT 1 FROM audit WHERE id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'le journal d''audit est en ajout seul'); END;

-- Avant l'insertion, un identifiant laissé à SQLite vaut -1 : la suite des
-- numéros se contrôle après, sans quoi une ligne -1 ou très grande bloquerait
-- toute écriture ultérieure.
CREATE TRIGGER audit_suite AFTER INSERT ON audit
WHEN NEW.id IS NOT (SELECT coalesce(max(id), 0) + 1 FROM audit WHERE id <> NEW.id)
BEGIN SELECT RAISE(ABORT, 'le journal d''audit se numérote sans trou'); END;

CREATE TRIGGER audit_modification BEFORE UPDATE ON audit
BEGIN SELECT RAISE(ABORT, 'le journal d''audit est en ajout seul'); END;

CREATE TRIGGER audit_suppression BEFORE DELETE ON audit
BEGIN SELECT RAISE(ABORT, 'le journal d''audit est en ajout seul'); END;
