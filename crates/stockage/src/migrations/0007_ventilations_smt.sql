-- Schéma 7 : ventilations données par l'utilisateur à une écriture de trésorerie,
-- pour les états du Système minimal de trésorerie. L'écriture reste intacte : la
-- ventilation se change ou se retire tant que l'exercice est ouvert, chaque geste
-- est à l'audit. Exercice clos (plus aucune période ouverte) : ni modification ni
-- retrait ; une écriture encore sans ventilation en reçoit une, une seule fois.
-- Rubrique : ligne du compte de résultat SMT (2, 3, 5 à 10), 11 achats de
-- matières et fournitures (ligne 5), 0 hors résultat.
-- Nombre : parts de la ventilation, pour la refuser complétée après coup.

CREATE TABLE ventilation_smt (
    exercice TEXT NOT NULL,
    journal TEXT NOT NULL,
    numero INTEGER NOT NULL,
    rubrique INTEGER NOT NULL CHECK (rubrique IN (0, 2, 3, 5, 6, 7, 8, 9, 10, 11)),
    montant INTEGER NOT NULL CHECK (montant <> 0),
    nombre INTEGER NOT NULL CHECK (nombre > 0),
    PRIMARY KEY (exercice, journal, numero, rubrique),
    FOREIGN KEY (exercice, journal, numero) REFERENCES ecriture (exercice, journal, numero)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER ventilation_smt_ajout BEFORE INSERT ON ventilation_smt
WHEN NOT EXISTS (SELECT 1 FROM periode WHERE exercice = NEW.exercice AND close_le IS NULL)
    AND (SELECT count(*) >= min(nombre) FROM ventilation_smt
         WHERE exercice = NEW.exercice AND journal = NEW.journal AND numero = NEW.numero)
BEGIN SELECT RAISE(ABORT, 'exercice clos : ses ventilations ne se modifient plus'); END;

CREATE TRIGGER ventilation_smt_modification BEFORE UPDATE ON ventilation_smt
WHEN NOT EXISTS (SELECT 1 FROM periode WHERE exercice = OLD.exercice AND close_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'exercice clos : ses ventilations ne se modifient plus'); END;

CREATE TRIGGER ventilation_smt_arrivee BEFORE UPDATE ON ventilation_smt
WHEN NOT EXISTS (SELECT 1 FROM periode WHERE exercice = NEW.exercice AND close_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'exercice clos : ses ventilations ne se modifient plus'); END;

CREATE TRIGGER ventilation_smt_retrait BEFORE DELETE ON ventilation_smt
WHEN NOT EXISTS (SELECT 1 FROM periode WHERE exercice = OLD.exercice AND close_le IS NULL)
BEGIN SELECT RAISE(ABORT, 'exercice clos : ses ventilations ne se modifient plus'); END;
