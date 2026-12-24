[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('Preflight','S1','S2','S3','S4')]
    [string]$Stage
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:GITHUB_REPOSITORY -cne 'tanveerahamed-labs/network-twin-windows' -or
    $env:GITHUB_REPOSITORY_ID -ne '1509603043' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64' -or $env:GITHUB_RUN_ID -notmatch '^\d+$' -or
    $env:GITHUB_REF -ne 'refs/heads/main' -or $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch' -or $env:GITHUB_RUN_ATTEMPT -ne '1') {
    throw 'Run only by manual dispatch on the private hosted Windows VM.'
}
if ((Get-Content -LiteralPath $env:GITHUB_EVENT_PATH -Raw | ConvertFrom-Json).repository.private -ne $true) {
    throw 'Private repository required.'
}
$Control = (Resolve-Path -LiteralPath $env:GITHUB_WORKSPACE).Path
# Each hosted job has a new VM. A stable path keeps run IDs out of compiled file locations.
$Root = if ($Stage -eq 'Preflight') { 'C:\ntw-' + $env:GITHUB_RUN_ID } else { "C:\ntw-$Stage-verified" }
if (Test-Path -LiteralPath $Root) {throw 'A fresh workspace is required.'}
$systemDrive = [IO.DriveInfo]::new('C')
$free = [math]::Floor($systemDrive.AvailableFreeSpace / 1MB)
$os = Get-CimInstance -ClassName Win32_OperatingSystem
$cpu = Get-CimInstance -ClassName Win32_ComputerSystem
Write-Host "NT HOST stage=$Stage control=$env:GITHUB_SHA image=$env:ImageOS imageVersion=$env:ImageVersion build=$($os.BuildNumber) processors=$($cpu.NumberOfLogicalProcessors) ramMiB=$([math]::Floor($cpu.TotalPhysicalMemory/1MB)) systemMiB=$free"
if ($systemDrive.DriveFormat -ne 'NTFS' -or $free -lt 6144) {throw 'Need at least 6 GiB free on NTFS C.'}
foreach ($var in 'APPDATA','LOCALAPPDATA','SystemRoot','USERPROFILE','windir') {
    $path = [Environment]::GetEnvironmentVariable($var)
    if ($path -notmatch '^[Cc]:\\' -or !(Test-Path -LiteralPath $path -PathType Container)) {throw "Unsuitable Windows profile path for $var"}
}
New-Item -ItemType Directory -Path $Root | Out-Null
$Scratch = Join-Path $Root 'tmp'
New-Item -ItemType Directory -Path $Scratch | Out-Null
$env:TEMP = $Scratch
$env:TMP = $Scratch
$env:TMPDIR = $Scratch
$packages = Join-Path $env:LOCALAPPDATA 'Packages'
if (!(Test-Path -LiteralPath $packages)) {New-Item -ItemType Directory -Path $packages | Out-Null}
if (!(Test-Path -LiteralPath $packages -PathType Container) -or ((Get-Item -LiteralPath $packages -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'A real local Packages directory is required.'}
$marker = Join-Path $Scratch 'ntfs-check.txt'
[IO.File]::WriteAllText($marker,'synthetic test')
Set-Content -LiteralPath $marker -Stream 'TestData' -Value 'native' -NoNewline
if ((Get-Content -LiteralPath $marker -Stream TestData -Raw) -ne 'native') {throw 'No NTFS stream readback.'}
$SystemZone = (Get-TimeZone).Id
foreach ($id in 'Eastern Standard Time','Pacific Standard Time','Arab Standard Time','UTC') {
    $null = [TimeZoneInfo]::FindSystemTimeZoneById($id)
}
Write-Host "NT HOST filesystem=NTFS streams=pass systemZone=$SystemZone namedZones=4"
$Candidates = Get-Content -LiteralPath (Join-Path $Control 'ci\candidates.json') -Raw | ConvertFrom-Json -AsHashtable
foreach ($name in 'S1','S2','S3','S4') {
    $record = $Candidates[$name]
    $candidate = git -C $Control rev-parse --verify "refs/remotes/origin/repair/$name"
    if ($LASTEXITCODE -ne 0 -or $candidate -cne $record.head) {throw "Unexpected source branch $name"}
    $oid = git -C $Control rev-parse --verify "$candidate^{tree}"
    if ($LASTEXITCODE -ne 0 -or $oid -cne $record.tree) {throw "Unexpected tree for $name"}
    git -C $Control merge-base --is-ancestor $record.base $candidate
    if ($LASTEXITCODE -ne 0) {throw "Missing parent for $name"}
    Write-Host "NT SOURCE stage=$name oid=$candidate tree=$oid"
}
$null = Get-Command rustup -CommandType Application
rustup toolchain list
if ($LASTEXITCODE -ne 0) { throw 'Rustup unavailable' }
Write-Host "NT READY stage=$Stage"
