# Installateur de développement

Installateur Windows de Kadenz Comptabilité pour les essais de l'équipe, sur le modèle de celui de Kadenz (application monoposte seule). Il n'est pas signé et ne se distribue pas. Pas de serveur, pas de mise à jour en ligne.

## Construction

Prérequis : Rust, WiX 5.0.1 et les extensions `WixToolset.BootstrapperApplications.wixext` et `WixToolset.Util.wixext` 5.0.1.

Depuis la racine du dépôt :

```powershell
.\installateur\construire.ps1
```

Le script compile `compta-app` : il suit les mêmes règles que toute compilation lourde du PC (verrou `.claude\verrou-cargo`, `CARGO_BUILD_JOBS=6`, `CARGO_TARGET_DIR` partagé). Avec une cible partagée entre arbres de travail, mettre à jour la date des sources juste après la prise du verrou, sinon cargo peut reprendre le code d'un autre arbre.

Sorties, hors de git, dans `<cible>\installateur` (`CARGO_TARGET_DIR`, sinon `target`) :

- `KadenzComptabilite.msi` ;
- `KadenzComptabiliteSetup-<version>.exe` ;
- `contenu\`, les fichiers livrés à côté de l'application.

Garder le verrou jusqu'à la fin de `construire.ps1`, pas seulement de cargo : WiX lit l'exécutable dans la cible partagée.

L'option `-SansCompilation` reprend l'exécutable déjà compilé. Elle ne s'emploie que juste après une compilation de ce même arbre, sans avoir rendu le verrou : le contrôle de date du script ne voit pas un exécutable venu d'un autre arbre.

**Polices.** Si la compilation trouve ABC Diatype, l'exécutable l'embarque. Pour un exécutable en Inter, donner à `KADENZ_POLICES` un dossier sans ces polices avant de compiler.

## Identifiants

| Élément | Valeur |
| --- | --- |
| Nom affiché | Kadenz Comptabilité |
| UpgradeCode du MSI | `ef01c8bc-f965-4b70-ac13-5db55bbf2568` |
| UpgradeCode de l'installateur | `9342c917-9d4b-4238-88cf-2a5cc25f3037` |
| Dossier d'installation (fixe) | `%ProgramFiles%\KadenzComptabilite` |
| Exécutable installé | `KadenzComptabilite.exe` |
| Registre | `HKLM\Software\KadenzComptabilite` |
| Raccourcis | « Kadenz Comptabilité », menu Démarrer et bureau |
| Données (non touchées) | `%APPDATA%\KadenzComptabilite` |

La désinstallation retire le programme, ses raccourcis et ses valeurs de registre. Elle ne supprime aucune donnée.

## Écarts avec le modèle

- Un seul paquet, sans édition multiposte.
- Assistant en français seul, sans extension C++ ni images.
- Dossier d'installation non modifiable, pour ne pas pouvoir installer dans le dossier d'un autre logiciel.
- Aucune suppression de données à la désinstallation.
- Fermeture de l'application demandée sans arrêt forcé.

## Non essayé

Rien n'a été compilé, construit ni lancé. Seules la syntaxe du script PowerShell et la forme XML des fichiers ont été contrôlées. Restent à vérifier :

- la construction par `construire.ps1`, les schémas WiX et les contrôles ICE ;
- l'affichage des pages de l'assistant et les boutons « Installer » et « Lancer » ;
- l'installation, la mise à jour, la réparation et la désinstallation ;
- la conservation des données après désinstallation ;
- la fermeture de l'application ouverte pendant une mise à jour ;
- la présence des bibliothèques d'exécution de Visual C++ sur un poste neuf.
