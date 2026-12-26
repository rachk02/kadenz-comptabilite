<#
.SYNOPSIS
    Construit l'installateur de développement de Kadenz Comptabilité :
    <cible>\installateur\KadenzComptabiliteSetup-<version>.exe.

.DESCRIPTION
    1. compile l'application en mode release (sauf -SansCompilation) ;
    2. construit le paquet MSI (KadenzComptabilite.wxs) et le soumet aux
       contrôles ICE ;
    3. l'enveloppe dans l'installateur .exe (KadenzComptabiliteSetup.wxs).
    <cible> est CARGO_TARGET_DIR s'il est défini, sinon target à la racine du
    dépôt. Rien n'est signé, rien n'est publié, rien n'est installé.

    Prérequis : WiX 5.0.1 et les extensions
    WixToolset.BootstrapperApplications.wixext et WixToolset.Util.wixext 5.0.1.

    Avant de lancer : docs/installateur-developpement.md (verrou de compilation
    et cible partagée).

.PARAMETER SansCompilation
    Reprend l'exécutable déjà compilé dans <cible>\release.

.PARAMETER Editeur
    Éditeur affiché par Windows.

.EXAMPLE
    .\installateur\construire.ps1
#>
param(
    [switch]$SansCompilation,
    [string]$Editeur = 'Mcarre'
)

$ErrorActionPreference = 'Stop'
$racine = Split-Path -Parent $PSScriptRoot
Set-Location $racine

function Executer([string]$exe, [string[]]$arguments) {
    # cargo et wix écrivent sur stderr même en réussite ; Windows PowerShell
    # traite cette sortie comme une erreur quand $ErrorActionPreference vaut Stop.
    $precedent = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $exe @arguments
        if ($LASTEXITCODE -ne 0) { throw "échec : $exe $($arguments -join ' ')" }
    } finally {
        $ErrorActionPreference = $precedent
    }
}

$cargoToml = Get-Content -Raw -Encoding UTF8 (Join-Path $racine 'Cargo.toml')
if ($cargoToml -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    throw "version introuvable dans [workspace.package] de Cargo.toml"
}
$version = $Matches[1]

$cible = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $racine 'target' }
$cible = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($cible)

if (-not $SansCompilation) {
    Executer 'cargo' @('build', '--release', '--locked', '-p', 'compta-app')
}
$compile = Join-Path $cible 'release\compta-app.exe'
if (-not (Test-Path -PathType Leaf $compile)) { throw "application compilée introuvable : $compile" }
# Sans compilation, un exécutable plus ancien que le dernier commit du code n'est
# pas celui du code présent.
if ($SansCompilation) {
    $dernierCommit = [DateTime]::Parse((git -C $racine log -1 --format=%cI -- crates vendor Cargo.toml Cargo.lock))
    if ((Get-Item $compile).LastWriteTime -lt $dernierCommit) {
        throw "l'exécutable est plus ancien que le dernier commit ($dernierCommit) : relancer sans -SansCompilation"
    }
}

# Toutes les sorties dans la cible de compilation, ignorée par git.
$sortie = Join-Path $cible 'installateur'
New-Item -ItemType Directory -Force $sortie | Out-Null
$icone = Join-Path $racine 'crates\app\compta.ico'
$msi = Join-Path $sortie 'KadenzComptabilite.msi'
$setup = Join-Path $sortie "KadenzComptabiliteSetup-$version.exe"
$communes = @('-arch', 'x64', '-d', "Version=$version", '-d', "Editeur=$Editeur", '-d', "Icone=$icone",
    '-intermediatefolder', (Join-Path $sortie 'obj'))

# Fichiers livrés à côté de l'application : LISEZMOI, licences des polices et des
# icônes, liste des composants libres. Le dossier est refait à chaque fois.
$contenu = Join-Path $sortie 'contenu'
if (Test-Path $contenu) { Remove-Item -Recurse -Force $contenu }
Copy-Item (Join-Path $PSScriptRoot 'contenu') $contenu -Recurse
$docs = Join-Path $contenu 'docs'
New-Item -ItemType Directory $docs | Out-Null
Copy-Item (Join-Path $racine 'crates\app\ui\polices\OFL-Inter.txt') $docs
Copy-Item (Join-Path $racine 'crates\app\ui\polices\OFL-SpaceGrotesk.txt') $docs
Copy-Item (Join-Path $racine 'crates\app\ui\icones\LICENCE-hugeicons.txt') $docs

$precedent = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$arbre = & cargo tree -p compta-app --locked -e normal,build --target x86_64-pc-windows-msvc --prefix none --format '{p}|{l}|{r}'
$codeArbre = $LASTEXITCODE
$ErrorActionPreference = $precedent
if ($codeArbre -ne 0) { throw "échec : cargo tree" }
# Sans les crates de ce dépôt, et sans les chemins locaux (composants de vendor).
$composants = $arbre |
    Where-Object { $_.Trim() -and $_ -notmatch '^compta-' } |
    ForEach-Object { ($_ -replace ' \(\*\)$', '') -replace ' \([A-Za-z]:[^)]*\)', '' } |
    Sort-Object -Unique
$licences = @(
    'Composants libres utilisés par Kadenz Comptabilité',
    'Liste établie à la compilation depuis Cargo.lock : nom, version, licence déclarée',
    'par l''auteur, dépôt. Le texte de chaque licence est publié dans le dépôt du composant.',
    ''
)
$licences += $composants | ForEach-Object {
    $p = $_ -split '\|', 3
    $lic = if ($p[1]) { $p[1] } else { 'voir le dépôt' }
    $depot = if ($p[2]) { $p[2] } else { 'https://crates.io' }
    "$($p[0]) : $lic ($depot)"
}
[System.IO.File]::WriteAllLines((Join-Path $docs 'Licences-tierces.txt'), [string[]]$licences, [System.Text.UTF8Encoding]::new($true))

Executer 'wix' (@('build', (Join-Path $PSScriptRoot 'KadenzComptabilite.wxs'), '-ext', 'WixToolset.Util.wixext',
    '-d', "Exe=$compile", '-d', "Contenu=$contenu", '-o', $msi) + $communes)
# Contrôles ICE de Windows Installer, sans rien installer. ICE43 et ICE57 sont
# écartés comme dans Kadenz : ils supposent une installation par compte, alors que
# le paquet est installé pour tout le poste.
Executer 'wix' @('msi', 'validate', '-sice', 'ICE43', '-sice', 'ICE57', $msi)
Executer 'wix' (@('build', (Join-Path $PSScriptRoot 'KadenzComptabiliteSetup.wxs'),
    '-ext', 'WixToolset.BootstrapperApplications.wixext', '-d', "Msi=$msi", '-o', $setup) + $communes)

Write-Host "Installateur de développement prêt, non signé, à ne pas distribuer : $setup"
