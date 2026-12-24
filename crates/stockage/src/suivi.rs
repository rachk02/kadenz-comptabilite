//! Avancement et annulation d'une tâche longue. Une tâche annulée n'écrit rien :
//! sa transaction est abandonnée et son fichier partiel supprimé.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::erreur::{Erreur, Resultat};

/// Ce que l'appelant veut savoir d'une tâche longue, et comment l'arrêter.
#[derive(Clone, Copy, Default)]
pub struct Suivi<'a> {
    /// Passé à vrai par un autre fil : la tâche s'arrête à l'étape suivante.
    pub arret: Option<&'a AtomicBool>,
    /// Appelé avec ce qui est fait et le total.
    pub avancement: Option<&'a dyn Fn(u64, u64)>,
}

impl Suivi<'_> {
    pub(crate) fn annule(&self) -> bool {
        self.arret.is_some_and(|a| a.load(Ordering::Relaxed))
    }

    pub(crate) fn etape(&self, fait: u64, total: u64) -> Resultat<()> {
        if self.annule() {
            return Err(Erreur::Annule);
        }
        if let Some(avancement) = self.avancement {
            avancement(fait, total);
        }
        Ok(())
    }
}
