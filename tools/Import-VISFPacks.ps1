# Windows PowerShell 5.1 or later. No downloads or game binaries.
param([string]$LarpRoot, [string]$SourceRoot)
$ErrorActionPreference = 'Stop'
$interactive = !$LarpRoot
function Select-Folder($message) {
    Add-Type -AssemblyName System.Windows.Forms
    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
    $dialog.Description = $message
    $dialog.ShowNewFolderButton = $false
    try {
        if ($dialog.ShowDialog() -ne 'OK') { throw 'Selection cancelled.' }
        return $dialog.SelectedPath
    } finally { $dialog.Dispose() }
}
function Assert-Plain($path) {
    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { throw "Skipped link $path" }
}
function Find-Packs($base) {
    foreach ($rel in @('mods\intimacy\packs','release\intimacy\packs','intimacy\packs','packs','.')) {
        $path = [IO.Path]::Combine($base,$rel)
        if (![IO.Directory]::Exists($path)) { continue }
        Assert-Plain $path
        foreach ($d in [IO.Directory]::EnumerateDirectories($path)) {
            if ([IO.File]::Exists((Join-Path $d 'pack.json'))) { return $path }
        }
    }
}
try {
    if (!$LarpRoot) { $LarpRoot = Select-Folder 'Select your LARP folder containing bin. Close the game first.' }
    $root = (Get-Item -LiteralPath $LarpRoot).FullName
    if (!(Test-Path -LiteralPath (Join-Path $root 'bin\plugins\visf.asi') -PathType Leaf)) { throw 'Select the LARP folder containing bin\plugins\visf.asi.' }
    $dest = $root
    foreach ($part in 'mods','intimacy','packs') {
        $dest = Join-Path $dest $part
        [void][IO.Directory]::CreateDirectory($dest)
        Assert-Plain $dest
    }
    if (!$SourceRoot) { $SourceRoot = Select-Folder 'Select an authorized extracted VISF distribution, old installation or packs folder.' }
    $source = Find-Packs (Get-Item -LiteralPath $SourceRoot).FullName
    if (!$source) { throw 'No pack folders found. Extract the archive first.' }
    $count = 0
    foreach ($dir in [IO.Directory]::GetDirectories($source)) {
        $tmp = $null
        try {
            Assert-Plain $dir
            $target = Join-Path $dest ([IO.Path]::GetFileName($dir))
            if (Test-Path -LiteralPath $target) { Write-Host "Keeping $target"; continue }
            $json = Join-Path $dir 'pack.json'
            if (![IO.File]::Exists($json)) { continue }
            Assert-Plain $json
            $raw = [IO.File]::ReadAllText($json)
            $manifest = ConvertFrom-Json -InputObject $raw
            if (!$manifest.stages -or $raw -match '"file"\s*:\s*"[^"\r\n]*\\') { throw 'Expected a simple pack with flat filenames and unescaped paths.' }
            $tmp = Join-Path (Split-Path $dest) ('import-' + [guid]::NewGuid())
            [void][IO.Directory]::CreateDirectory($tmp)
            foreach ($stage in $manifest.stages) {
                $name = $stage.file
                if ($name -isnot [string] -or $name -notmatch '^[a-z0-9_][a-z0-9_. ()-]*\.panim\z' -or $name -match '^(con|prn|aux|nul|com\d|lpt\d)\.') { throw 'Unsupported animation filename' }
                $file = Join-Path $dir $name
                Assert-Plain $file
                $copy = Join-Path $tmp $name
                if ([IO.File]::Exists($copy)) { continue }
                [IO.File]::Copy($file,$copy)
                $stream = [IO.File]::OpenRead($copy)
                try {
                    $header = New-Object byte[] 4
                    if ($stream.Length -lt 32 -or $stream.Read($header,0,4) -ne 4 -or [Text.Encoding]::ASCII.GetString($header) -cne 'PANM') { throw 'Invalid animation header' }
                } finally { $stream.Dispose() }
            }
            [IO.File]::WriteAllText((Join-Path $tmp 'pack.json'),$raw)
            [IO.Directory]::Move($tmp,$target)
            $tmp = $null
            $count++
        } catch { Write-Warning "$dir - $_" }
        finally { if ($tmp -and [IO.Directory]::Exists($tmp)) { [IO.Directory]::Delete($tmp,$true) } }
    }
    Write-Host "Imported $count pack(s) into $dest. Existing folders were kept."
    if ($env:BBC_INTIMACY_PACKS) { Write-Warning 'BBC_INTIMACY_PACKS can override this location.' }
} finally { if ($interactive) { [void](Read-Host 'Press Enter to close') } }
