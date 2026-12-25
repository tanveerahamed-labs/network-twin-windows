# Only synthetic event data is used. Never execute the desktop or set a live event.
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'public_dispatch.ps1')
$runtime=@{
    GITHUB_ACTIONS='true'
    GITHUB_EVENT_NAME='workflow_dispatch'
    GITHUB_REPOSITORY='tanveerahamed-labs/network-twin-windows'
    GITHUB_REPOSITORY_ID='1509603043'
    GITHUB_REF='refs/heads/main'
    GITHUB_RUN_ATTEMPT='1'
    GITHUB_ACTOR_ID='150244631'
    GITHUB_ACTOR='Tanveerahamed-Dev'
    GITHUB_TRIGGERING_ACTOR='Tanveerahamed-Dev'
    RUNNER_ENVIRONMENT='github-hosted'
    RUNNER_OS='Windows'
    RUNNER_ARCH='X64'
    GITHUB_RUN_ID='1'
    GITHUB_SHA=('ab' * 20)
}
$sample='{"repository":{"id":1509603043,"full_name":"tanveerahamed-labs/network-twin-windows","private":false,"visibility":"public","fork":false,"default_branch":"main"},"sender":{"id":150244631,"login":"Tanveerahamed-Dev"}}'
$payload=ConvertFrom-Json -InputObject $sample
if (!(Test-NetworkTwinDispatch $runtime $payload)) { throw 'Valid public dispatch rejected' }
$count=0
foreach($key in $runtime.Keys) {
    $bad=$runtime.Clone()
    $bad.Remove($key)
    if(Test-NetworkTwinDispatch $bad $payload){ throw "Missing $key accepted" }
    $bad[$key]='untrusted'
    if(Test-NetworkTwinDispatch $bad $payload){ throw "Changed $key accepted" }
    $count+=2
}
foreach($case in @(
    @('repository','id',1509603044), @('repository','full_name','another-owner/network-twin-windows'),
    @('repository','fork',$true), @('repository','fork','false'),
    @('repository','private',$true), @('repository','private','false'),
    @('repository','visibility','private'), @('repository','default_branch','next'),
    @('sender','id',1), @('sender','login','another-owner')
)){
    $data=ConvertFrom-Json -InputObject $sample
    $node=$data.($case[0])
    $node.($case[1])=$case[2]
    if(Test-NetworkTwinDispatch $runtime $data){throw "Incorrect $($case[1]) accepted"}
    $node.PSObject.Properties.Remove($case[1])
    if(Test-NetworkTwinDispatch $runtime $data){throw "Omitted $($case[1]) accepted"}
    $count+=2
}
foreach($key in 'repository','sender'){
    $data=ConvertFrom-Json -InputObject $sample
    $data.PSObject.Properties.Remove($key)
    if(Test-NetworkTwinDispatch $runtime $data){throw "Omitted $key accepted"}
    $count++
}
foreach($event in 'push','pull_request','pull_request_target','workflow_run','schedule'){
    $bad=$runtime.Clone()
    $bad.GITHUB_EVENT_NAME=$event
    if(Test-NetworkTwinDispatch $bad $payload){ throw "Unexpected event accepted" }
    $count++
}
foreach($case in @(@('GITHUB_RUN_ATTEMPT','2'),@('GITHUB_REF','refs/heads/repair/S1'),@('RUNNER_ENVIRONMENT','self-hosted'))){
    $bad=$runtime.Clone()
    $bad[$case[0]]=$case[1]
    if(Test-NetworkTwinDispatch $bad $payload){throw "Rejected scenario accepted"}
    $count++
}
Write-Output "NT DISPATCH_TEST owner=1 rejected=$count"
