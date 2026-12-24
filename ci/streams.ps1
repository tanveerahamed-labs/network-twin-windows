[CmdletBinding()]
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$dir = Get-Item -LiteralPath $Folder -Force
if (!$dir.PSIsContainer -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Unexpected package directory'
}
$files = @(Get-ChildItem -LiteralPath $dir.FullName -File -Recurse -Force)
foreach ($file in $files) {
    $streams = @(Get-Item -LiteralPath $file.FullName -Stream '*' -Force)
    if ($streams.Count -ne 1 -or $streams[0].Stream -cnotin @(':$DATA','::$DATA') -or
        $streams[0].Length -ne $file.Length) {
        throw 'An unexpected NTFS stream or length was found'
    }
}
Write-Output $files.Count
