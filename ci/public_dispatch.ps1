# The workflow job and the local entry point must agree on the owner and source.
# Kept compatible with both hosted pwsh and the Windows PowerShell desktop probe.
function Test-NetworkTwinDispatch {
    param(
        [Parameter(Mandatory)][System.Collections.IDictionary]$Runtime,
        [Parameter(Mandatory)][object]$Payload
    )
    $expected = @{
        GITHUB_ACTIONS = 'true'
        GITHUB_EVENT_NAME = 'workflow_dispatch'
        GITHUB_REPOSITORY = 'tanveerahamed-labs/network-twin-windows'
        GITHUB_REPOSITORY_ID = '1509603043'
        GITHUB_REF = 'refs/heads/main'
        GITHUB_RUN_ATTEMPT = '1'
        GITHUB_ACTOR_ID = '150244631'
        GITHUB_ACTOR = 'Tanveerahamed-Dev'
        GITHUB_TRIGGERING_ACTOR = 'Tanveerahamed-Dev'
        RUNNER_ENVIRONMENT = 'github-hosted'
        RUNNER_OS = 'Windows'
        RUNNER_ARCH = 'X64'
    }
    foreach ($field in $expected.Keys) {
        if ($Runtime[$field] -cne $expected[$field]) { return $false }
    }
    if ($Runtime['GITHUB_RUN_ID'] -cnotmatch '^[1-9][0-9]*$' -or
        $Runtime['GITHUB_SHA'] -cnotmatch '^[a-f0-9]{40}$') { return $false }
    $repository = $Payload.PSObject.Properties['repository']
    $sender = $Payload.PSObject.Properties['sender']
    if ($null -eq $repository -or $null -eq $sender) { return $false }
    $source = $repository.Value
    $caller = $sender.Value
    if ($null -eq $source -or $null -eq $caller) { return $false }
    foreach ($field in 'id','full_name','private','visibility','fork','default_branch') {
        if ($null -eq $source.PSObject.Properties[$field]) { return $false }
    }
    if ($null -eq $caller.PSObject.Properties['id'] -or $null -eq $caller.PSObject.Properties['login']) {
        return $false
    }
    return (
        [string]$source.id -ceq $expected.GITHUB_REPOSITORY_ID -and
        $source.full_name -ceq $expected.GITHUB_REPOSITORY -and
        $source.visibility -ceq 'public' -and
        $source.private -is [bool] -and !$source.private -and
        $source.fork -is [bool] -and !$source.fork -and
        $source.default_branch -ceq 'main' -and
        [string]$caller.id -ceq $expected.GITHUB_ACTOR_ID -and
        $caller.login -ceq $expected.GITHUB_ACTOR
    )
}

function Assert-NetworkTwinDispatch {
    $runtime = [Environment]::GetEnvironmentVariables()
    if ($runtime['GITHUB_ACTIONS'] -cne 'true' -or !$runtime['GITHUB_EVENT_PATH']) {
        throw 'A GitHub Actions event is required.'
    }
    $payload = Get-Content -LiteralPath $runtime['GITHUB_EVENT_PATH'] -Raw -Encoding UTF8 | ConvertFrom-Json
    if (!(Test-NetworkTwinDispatch -Runtime $runtime -Payload $payload)) {
        throw 'Only the owner may start a fresh public Windows verification on the original main branch.'
    }
    $env:NTW_PUBLIC_DISPATCH = 'verified'
}
