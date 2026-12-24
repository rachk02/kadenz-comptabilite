//! Écran en cours de construction.

use std::sync::mpsc::Sender;

use crate::FenetrePrincipale;
use crate::session::Ordre;

pub(crate) fn installer(_fenetre: &FenetrePrincipale, _envoi: Sender<Ordre>) {}
