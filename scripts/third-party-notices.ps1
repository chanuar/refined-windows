<#
.SYNOPSIS
Writes the licenses of the third-party code inside refined-windows.exe to a folder.

.DESCRIPTION
THIRD-PARTY-NOTICES.txt has the license text that each crate linked into the executable ships
with. Build tools and procedural macros are left out, because no code of theirs is in the
executable. RUST-LIBRARY-NOTICES.html is the notice that the Rust toolchain ships for its
standard library, which is linked in too. A crate without a license file stops the script.

.PARAMETER Folder
Where to write both files. It has to exist.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts\third-party-notices.ps1 -Folder dist
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Folder
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$Target = 'x86_64-pc-windows-msvc'
$Rule = '=' * 80

function Get-LinkedCrate {
    $listed = cargo tree --package refined-windows --locked --target $Target --edges 'normal,no-proc-macro' --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
    $listed -replace '^(\S+) v(\S+).*$', '$1@$2' | Sort-Object -Unique
}

function Get-LicenseText($Crate) {
    $folder = Split-Path $Crate.manifest_path
    $files = @(Get-ChildItem $folder -File | Where-Object Name -Match '^(license|copying|unlicense|notice)' | Sort-Object Name)
    $needsAll = $Crate.license -match '\bAND\b'
    $mit = @($files | Where-Object Name -Match 'mit')
    if ($mit.Count -gt 0 -and -not $needsAll) { $files = $mit }
    if ($files.Count -eq 0) { throw "$($Crate.name) $($Crate.version) has no license file" }
    $texts = $files | ForEach-Object { [IO.File]::ReadAllText($_.FullName).Replace("`r`n", "`n").Trim() }
    $texts -join "`n`n"
}

$Folder = (Resolve-Path $Folder).ProviderPath
$metadata = cargo metadata --locked --format-version 1 --filter-platform $Target | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$linked = Get-LinkedCrate
$crates = @($metadata.packages |
    Where-Object { $_.source -and $linked -contains "$($_.name)@$($_.version)" } |
    Sort-Object name)
if ($crates.Count -eq 0) { throw 'No third-party crates were found' }

$sections = $crates |
    Group-Object { Get-LicenseText $_ } |
    ForEach-Object {
        $names = $_.Group | ForEach-Object { "$($_.name) $($_.version) ($($_.license))`n    $($_.repository)" }
        @($Rule, ($names -join "`n"), $Rule, '', $_.Name) -join "`n"
    }
$intro = @(
    'Refined Windows contains code from the projects below. Each one keeps its own license.'
    'The Rust standard library is also included: see RUST-LIBRARY-NOTICES.html.'
) -join "`n"
$notices = (@($intro) + $sections) -join "`n`n"
[IO.File]::WriteAllText((Join-Path $Folder 'THIRD-PARTY-NOTICES.txt'), $notices.Replace("`n", "`r`n") + "`r`n")

$library = Join-Path (rustc --print sysroot) 'share\doc\rust\COPYRIGHT-library.html'
if (-not (Test-Path $library)) { throw "The Rust toolchain has no $library" }
Copy-Item $library (Join-Path $Folder 'RUST-LIBRARY-NOTICES.html')
"Wrote the licenses of $($crates.Count) crates and of the Rust standard library to $Folder"
