-- Schéma 7 : ventilations données par l'utilisateur à une écriture de trésorerie,
-- pour les états du Système minimal de trésorerie. L'écriture reste intacte : la
-- ventilation se change ou se retire, chaque geste est à l'audit.
-- Rubrique : ligne du compte de résultat SMT (2, 3, 5 à 10), 0 hors résultat.

CREATE TABLE ventilation_smt (
    exercice TEXT NOT NULL,
    journal TEXT NOT NULL,
    numero INTEGER NOT NULL,
    rubrique INTEGER NOT NULL CHECK (rubrique IN (0, 2, 3, 5, 6, 7, 8, 9, 10)),
    montant INTEGER NOT NULL CHECK (montant <> 0),
    PRIMARY KEY (exercice, journal, numero, rubrique),
    FOREIGN KEY (exercice, journal, numero) REFERENCES ecriture (exercice, journal, numero)
) STRICT, WITHOUT ROWID;
