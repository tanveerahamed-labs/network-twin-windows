# Called after the hosted-only inspector has located the exact Network Twin process.
if ($env:GITHUB_REPOSITORY_ID -cne '1509603043' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $stage -notin @('S1','S2','S3','S4') -or $spot -cne "C:\ntw-$stage-verified\e\software" -or
    $env:NTW_SUITE -cnotin @('save','reopen','handoff','import','out-of-scope','wrong-output','stage-save','stage-open') -or $null -eq $proc -or $proc.HasExited) {
    throw 'A hosted UI test is required'
}
$script:filePhase='startup'
$script:descendants=[Windows.Automation.TreeScope]::Descendants
$script:trueItems=[Windows.Automation.Condition]::TrueCondition
function Write-FileCheck([string]$Name,[bool]$OK){
    $script:filePhase=$Name
    Write-View ([ordered]@{status='file-check';suite=$env:NTW_SUITE;name=$Name;ok=$OK})
    if(!$OK){throw "Failed $Name"}
}
function Get-AppElements {
    if($proc.HasExited -or [TestWindow]::GetForegroundWindow() -ne $window -or [TestWindow]::FindApp($proc.Id) -ne $window){throw 'App inactive'}
    $top=[Windows.Automation.AutomationElement]::FromHandle($window)
    if($top.Current.ProcessId -ne $proc.Id -or $top.Current.Name -cne 'Network Twin'){throw 'Different process'}
    return $top.FindAll($script:descendants,$script:trueItems)
}
function Find-TestControl([string]$Kind,[string]$Caption,[int]$Seconds=8){
    $end=[datetime]::UtcNow.AddSeconds($Seconds)
    do{
        if([TestWindow]::GetForegroundWindow() -eq $window){
            foreach($el in @(Get-AppElements)){
                try{
                    $info=$el.Current
                    if(($Kind -eq '*' -or $info.ControlType.ProgrammaticName -ceq "ControlType.$Kind") -and
                       $info.ProcessId -eq $proc.Id -and ([string]$info.Name).StartsWith($Caption,[StringComparison]::Ordinal)){
                       return $el
                    }
                }catch [Windows.Automation.ElementNotAvailableException]{}
            }
        }
        Start-Sleep -Milliseconds 240
    }while([datetime]::UtcNow -lt $end)
    return $null
}
function Test-Sighted([string]$Caption,[string]$Name){
    $script:filePhase=$Name
    $target=Find-TestControl '*' $Caption
    Write-FileCheck $Name ($null -ne $target)
}
function Send-TestKey([int]$Key,[int]$Modifier=0,[int]$Delay=520) {
    if(![TestWindow]::Press($window,$proc.Id,$Key,$Modifier)){throw 'App lost keyboard'}
    Start-Sleep -Milliseconds $Delay
}
function Test-CurrentField([string]$Caption,[string]$Kind) {
    $curr=[Windows.Automation.AutomationElement]::FocusedElement
    if($null -eq $curr){return $false}
    $u=$curr.Current
    return ($u.ProcessId -eq $proc.Id -and $u.IsEnabled -and $u.HasKeyboardFocus -and
       $u.ControlType.ProgrammaticName -ceq "ControlType.$Kind" -and ([string]$u.Name).StartsWith($Caption,[StringComparison]::Ordinal))
}
function Invoke-TestCommand([string]$Phrase,[string]$Start,[string]$Kind='Button'){
    if($Phrase -cnotmatch '^[A-Z0-9 ]{3,30}$'){throw 'Test search must be fixed text'}
    $script:filePhase="search $Phrase"
    Send-TestKey 117
    if(!(Test-CurrentField 'Find a control' 'Edit')){throw 'Missing finder'}
    foreach($letter in $Phrase.ToCharArray()){Send-TestKey ([int]$letter) 0 70}
    Start-Sleep -Milliseconds 260
    if(!(Test-CurrentField 'Find a control' 'Edit')){throw 'Lost finder'}
    Send-TestKey 13
    $ok=Test-CurrentField $Start $Kind
    Write-FileCheck "focus $Phrase" $ok
    if($Kind -eq 'Button'){ Send-TestKey 13 }
}
function Write-NativeReference {
    # An independent in-memory native edit control on this same runner.
    # It is invisible, has no owner in the application and receives no keystrokes.
    $field=$null
    $font=$null
    $result=[ordered]@{status='native-text';control='TextBox';visible=$false;exact=$false;latin=@();arabic=@();direction='inconclusive'}
    try {
        $field=New-Object System.Windows.Forms.TextBox
        $field.Visible=$false
        $field.Width=920
        $font=[System.Drawing.Font]::new('Segoe UI',13)
        $field.Font=$font
        $field.Text=[TestWindow]::Fixture
        $null=$field.Handle
        $result.visible=$field.Visible
        $result.exact=($field.Text -ceq [TestWindow]::Fixture)
        $result.latin=@(1,2,3,4|ForEach-Object {$field.GetPositionFromCharIndex($_).X})
        $result.arabic=@(7,8,9,10|ForEach-Object {$field.GetPositionFromCharIndex($_).X})
        $result.interior=@(13,14,15,16|ForEach-Object {$field.GetPositionFromCharIndex($_).X})
        $a=$result.arabic
        $l=$result.latin
        if($l.Count -eq 4 -and $a.Count -eq 4 -and $l[0] -lt $l[1] -and $l[1] -lt $l[2] -and $l[2] -lt $l[3]){
            $result.direction=if($a[0] -gt $a[1] -and $a[1] -gt $a[2] -and $a[2] -gt $a[3]){'opposite-progressions'}else{'unconfirmed'}
        }
    }catch{$result.direction='inconclusive'}
    finally{
        if($null -ne $field){$field.Dispose()}
        if($null -ne $font){$font.Dispose()}
    }
    Write-View $result
}
function Write-TextGeometry($Entry){
    $state='unsupported'
    $arabic=@()
    $interior=@()
    $latin=@()
    try {
        $pattern=$null
        if($Entry.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern,[ref]$pattern)){
            $state='partial'
            $text=$pattern.DocumentRange.GetText(512)
            $start=[Windows.Automation.Text.TextPatternRangeEndpoint]::Start
            $end=[Windows.Automation.Text.TextPatternRangeEndpoint]::End
            $unit=[Windows.Automation.Text.TextUnit]::Character
            if($text -ceq [TestWindow]::Fixture){
                foreach($i in @(1,2,3,4,7,8,9,10,13,14,15,16)){
                    $r=$pattern.DocumentRange.Clone()
                    $r.MoveEndpointByRange($end,$r,$start)
                    $moved=$r.MoveEndpointByUnit($start,$unit,$i)
                    $one=$r.MoveEndpointByUnit($end,$unit,1)
                    $xy=@($r.GetBoundingRectangles())
                    if($moved -eq $i -and $one -eq 1 -and $r.GetText(2) -ceq [string]$text[$i] -and $xy.Count -eq 1 -and $xy[0].Width -gt 0){
                        if($i -lt 5){$latin+=[double]$xy[0].Left}elseif($i -lt 12){$arabic+=[double]$xy[0].Left}else{$interior+=[double]$xy[0].Left}
                    }
                }
                if($latin.Count -eq 4 -and $arabic.Count -eq 4) {
                    $ltr=$latin[0] -lt $latin[1] -and $latin[1] -lt $latin[2] -and $latin[2] -lt $latin[3]
                    $rtl=$arabic[0] -gt $arabic[1] -and $arabic[1] -gt $arabic[2] -and $arabic[2] -gt $arabic[3]
                    $state=if($ltr -and $rtl){'directions-visible'}else{'direction-mismatch'}
                }
            }
        }
    }catch{$state='inconclusive'}
    Write-View ([ordered]@{status='geometry';suite=$env:NTW_SUITE;state=$state;latin=$latin;arabic=$arabic;interior=$interior})
}
function Read-TestNote([string]$Name) {
    $script:filePhase=$Name
    $entry=Find-TestControl 'Edit' 'Reviewer'
    if($null -eq $entry){throw 'No review note field'}
    $p=$null
    $text=$null
    $role='unavailable'
    if($entry.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$p)){
       $text=[string]$p.Current.Value
       $role='Value'
    }elseif($entry.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern,[ref]$p)){
       $text=([string]$p.DocumentRange.GetText(512)).TrimEnd([char]13,[char]10)
       $role='Text'
    }
    Write-View ([ordered]@{status='note';pattern=$role;characters=$text.Length;exact=($text -ceq [TestWindow]::Fixture)})
    Write-TextGeometry $entry
    # Continue into the save even on a provider mismatch to distinguish UIA from storage.
    Write-View ([ordered]@{status='file-check';suite=$env:NTW_SUITE;name=$Name;ok=($text -ceq [TestWindow]::Fixture)})
}

function Invoke-OwnedDialog([string]$Kind,[string]$Leaf) {
    $script:filePhase="dialog $Kind $Leaf"
    if(("$Kind/$Leaf") -cnotin @('save/review.sqlite3','open/review.sqlite3','save/limited','folder/invalid','folder/inputs','folder/different','open/scope.sqlite3','save/study-review','folder/study-review')){
       throw 'Unapproved path'
    }
    $file=[IO.Path]::Combine($spot,$Leaf)
    if([IO.Path]::GetFullPath($file) -cne $file){throw 'Invalid destination'}
    if($Kind -eq 'save' -and ([IO.File]::Exists($file) -or [IO.Directory]::Exists($file))){throw 'Output already exists'}
    if($Kind -eq 'open' -and ![IO.File]::Exists($file)){throw 'Missing catalog'}
    if($Kind -eq 'folder' -and ![IO.Directory]::Exists($file)){throw 'Missing inputs'}
    $end=[datetime]::UtcNow.AddSeconds(12)
    $handle=[IntPtr]::Zero
    do {
       $front=[TestWindow]::GetForegroundWindow()
       if ($front -ne $window -and $front -in [TestWindow]::Own($proc.Id) -and
           [TestWindow]::Visible($front) -and [TestWindow]::ClassName($front) -ceq '#32770'){
          $handle=$front
          break
       }
       Start-Sleep -Milliseconds 180
    }while([datetime]::UtcNow -lt $end)
    if($handle -eq [IntPtr]::Zero){throw 'No owned file dialog'}
    $null=[TestWindow]::ShowWindowAsync($handle,3)
    Start-Sleep -Milliseconds 950
    $dialog=[Windows.Automation.AutomationElement]::FromHandle($handle)
    if($dialog.Current.ProcessId -ne $proc.Id -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Unexpected dialog owner'}
    $expected=@{save='Save';open='Open';folder='Select Folder'}[$Kind]
    $ids=@()
    $buttonHints=@()
    $editHints=@()
    $edits=@()
    $actions=@()
    $widgets=@($dialog.FindAll($script:descendants,$script:trueItems))
    $native=@([TestWindow]::DialogParts($handle,$proc.Id))
    foreach ($owned in $native) {
        $found=[Windows.Automation.AutomationElement]::FromHandle($owned)
        if ($found.Current.ProcessId -eq $proc.Id){$widgets+=$found}
    }
    $seen=@{}
    foreach ($x in $widgets){
      try{
        $item=$x.Current
        $cls=$item.ControlType.ProgrammaticName.Split('.')[-1]
        if ($cls -notin @('Edit','Button','ComboBox')){continue}
        $runtime=($x.GetRuntimeId() -join '.')
        if (!$runtime -or $seen.ContainsKey($runtime)){continue}
        $seen[$runtime]=$true
        $id=[string]$item.AutomationId
        $same=($item.ProcessId -eq $proc.Id)
        $label=([string]$item.Name).Trim()
        $editName=($label -match '^(File name|Folder)(:|$)')
        $actionName=($label -eq $expected)
        $ok=($same -and $item.IsEnabled -and !$item.IsOffscreen)
        if ($id -cmatch '^[A-Za-z0-9]{1,32}$'){$ids+="$cls/$id"}
        if($cls -eq 'Edit' -or ($cls -eq 'Button' -and ($actionName -or $id -ceq '1'))){
            $desc=[ordered]@{role=$cls;id=($id -replace '[^0-9A-Za-z_-]','');owned=$same;enabled=$item.IsEnabled;off=$item.IsOffscreen;edit=$editName;confirm=$actionName;focus=$item.HasKeyboardFocus}
            if($cls -eq 'Edit'){$editHints+=$desc}else{$buttonHints+=$desc}
        }
        if(!$ok){continue}
        if($cls -eq 'Edit' -and $id -in @('1001','1148','1152') -and $editName){
           $edits+=$x
        }
        if($cls -eq 'Button' -and $id -ceq '1' -and $actionName){
           $actions+=$x
        }
      }catch [Windows.Automation.ElementNotAvailableException]{}
    }
    $api='uia'
    $apiResult='present'
    if($edits.Count -eq 0 -and $actions.Count -eq 0 -and $native.Count -eq 2){
       $api='win32'
       $apiResult=[TestWindow]::SubmitFixture($handle,$proc.Id,$stage,$Kind,$Leaf)
    }
    Write-View ([ordered]@{status='native-dialog';dialog_type=$Kind;target=$Leaf;api=$api;provider=$nativeProvider;confirmation=$apiResult;fields=$edits.Count;buttons=$actions.Count;children=$widgets.Count;direct=$native.Count;ids=@($ids|Select-Object -First 35);editHints=$editHints;buttonHints=$buttonHints})
    if($api -eq 'uia'){
    if($edits.Count -ne 1 -or $actions.Count -ne 1){throw 'Ambiguous dialog'}
    if($actions[0].Current.Name -ne $expected){throw 'Unrecognized action'}
    $field=$edits[0].GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if($field.Current.IsReadOnly -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Input unavailable'}
    $field.SetValue($file)
    Start-Sleep -Milliseconds 260
    if($field.Current.Value -cne $file -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Path not confirmed'}
    $confirmation=$actions[0].GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
    $confirmation.Invoke()
    }elseif($apiResult -cne 'confirmed'){throw 'No verified platform control pair'}
    Start-Sleep -Milliseconds 650
    $end=[datetime]::UtcNow.AddSeconds(9)
    while([TestWindow]::GetForegroundWindow() -ne $window -and [datetime]::UtcNow -lt $end){Start-Sleep -Milliseconds 200}
    Write-FileCheck "accepted $Kind $Leaf" ([TestWindow]::GetForegroundWindow() -eq $window -and ![TestWindow]::Visible($handle))
}

function Invoke-StageReview {
    if ($stage -notin @('S2','S3','S4')){throw 'Only study stages accepted'}
    $initial=@{S2='Flow forecast';S3='Change review';S4='Client journeys'}[$stage]
    $ready=@{S2='Review verified.';S3='Saved bytes, result, map and next check verified.';S4='Case saved.'}[$stage]
    $reloaded=@{S2='Saved review';S3='Saved bytes, result, map and next check verified.';S4='SOURCE'}[$stage]
    $leaf='study-review'
    Test-Sighted $initial 'current study'
    if($env:NTW_SUITE -eq 'stage-save'){
        if($stage -eq 'S4'){
            Invoke-TestCommand 'SAVE CASE' 'Save case'
        }else{
            Invoke-TestCommand 'SAVE REVIEW' 'Save review'
        }
        Invoke-OwnedDialog 'save' $leaf
        Test-Sighted $ready 'verified output'
    }else{
        if($stage -eq 'S4'){
            Invoke-TestCommand 'REOPEN CASE' 'Reopen case'
        }else{
            Invoke-TestCommand 'REOPEN' 'Reopen'
        }
        Invoke-OwnedDialog 'folder' $leaf
        Test-Sighted $reloaded 'verified saved origin'
    }
    Write-FileCheck 'review folder present' ([IO.Directory]::Exists("$spot\$leaf"))
    $keys=@()
    foreach($entry in @(Get-AppElements)){
        $v=$entry.Current
        if($v.ProcessId -ne $proc.Id -or $v.ControlType.ProgrammaticName -cne 'ControlType.Text'){continue}
        $s=([string]$v.Name -replace '\s+',' ').Trim()
        if($stage -eq 'S4' -and $s -cmatch '^Input ([0-9a-f]{12})$'){$keys+=$Matches[1]}
        if($stage -ne 'S4' -and $s -cmatch '^[a-f0-9]{16}$'){$keys+=$s}
    }
    Write-View ([ordered]@{status='applied-view';stage=$stage;phase=$env:NTW_SUITE;keys=@($keys|Select-Object -Unique)})
    Test-Sighted $initial 'same study active'
}

function Invoke-SyntheticFileExercise {
  try {
    Start-Sleep -Milliseconds 1150
    if($env:NTW_SUITE -in @('stage-save','stage-open')){
        Invoke-StageReview
    }else{
    Test-Sighted 'ca5a25a1a604fd47' 'original applied'
    switch($env:NTW_SUITE){
      'save' {
        Write-NativeReference
        Send-TestKey 51 17
        Invoke-TestCommand 'REVIEWER' 'Reviewer' 'Edit'
        $ok=[TestWindow]::ReviewText($window,$proc.Id)
        Write-FileCheck 'typed mixed note' $ok
        Start-Sleep -Milliseconds 640
        Test-Sighted 'Unsaved changes' 'draft changed'
        Read-TestNote 'mixed text exact'
        Send-TestKey 50 17
        Send-TestKey 70 17
        if(!(Test-CurrentField 'Find source ID or value' 'Edit')){throw 'Wrong filter'}
        Send-TestKey 66
        Send-TestKey 49
        Send-TestKey 114
        Test-Sighted 'Bytes [75, 102)' 'B1 selected'
        Send-TestKey 83 17
        Invoke-OwnedDialog 'save' 'review.sqlite3'
        Test-Sighted 'Saved as revision 1.' 'reported save'
        $after=@([IO.Directory]::GetFiles($spot)|ForEach-Object {[IO.Path]::GetFileName($_)}|Where-Object {$_ -cmatch '^[A-Za-z0-9_.-]{1,60}$'})
        Write-View ([ordered]@{status='catalog-output';expected='review.sqlite3';files=$after})
        Write-FileCheck 'catalog exists' ([IO.File]::Exists("$spot\review.sqlite3"))
      }
      'reopen' {
        Send-TestKey 51 17
        Invoke-TestCommand 'CHOOSE CATA' 'Choose catalog'
        Invoke-OwnedDialog 'open' 'review.sqlite3'
        Test-Sighted 'Revision 1' 'catalog listed'
        Invoke-TestCommand 'REVISION 1' 'Revision 1'
        Test-Sighted 'Saved revision 1' 'catalog reapplied'
        Test-Sighted 'PHYSICAL INPUTS' 'page restored'
        Test-Sighted 'Bytes [75, 102)' 'selected source restored'
        Test-Sighted '1 matches' 'filter restored'
        Send-TestKey 51 17
        Read-TestNote 'mixed text reopened'
      }
      'handoff' {
        Send-TestKey 52 17
        Invoke-TestCommand 'WRITE LIM' 'Write limited example'
        Invoke-OwnedDialog 'save' 'limited'
        Test-Sighted 'Limited example written and checked.' 'handoff read back'
        Write-FileCheck 'handoff exists' ([IO.Directory]::Exists("$spot\limited"))
      }
      'wrong-output' {
        Send-TestKey 52 17
        Invoke-TestCommand 'COMPARE AN' 'Compare an existing'
        Invoke-OwnedDialog 'folder' 'different'
        Test-Sighted 'Could not apply' 'different transfer held'
        Test-Sighted 'Still showing' 'previous answer retained'
        Test-Sighted 'ca5a25a1a604fd47' 'previous identity retained'
      }
      'out-of-scope' {
        Send-TestKey 51 17
        $radio=Find-TestControl 'RadioButton' 'Limited'
        if($null -eq $radio){throw 'No limited scope option'}
        $radio.SetFocus()
        Start-Sleep -Milliseconds 450
        Write-FileCheck 'limited focus' (Test-CurrentField 'Limited' 'RadioButton')
        Send-TestKey 32
        Invoke-TestCommand 'CHOOSE CATA' 'Choose catalog'
        Invoke-OwnedDialog 'open' 'scope.sqlite3'
        Test-Sighted 'Revision 1' 'limited catalog listed'
        Invoke-TestCommand 'REVISION 1' 'Revision 1'
        Test-Sighted 'Could not apply' 'out of scope held'
        Test-Sighted 'ca5a25a1a604fd47' 'previous identity retained'
        $all=@(Get-AppElements)
        $leaked=@($all|Where-Object {$_.Current.Name -like '*UNAUTHORIZED-NOTE-TEST*'})
        Write-FileCheck 'no note exposed' ($leaked.Count -eq 0 -and $null -eq (Find-TestControl 'Edit' 'Reviewer' 1))
      }
      'import' {
        Send-TestKey 79 17
        Invoke-TestCommand 'SELECT FOLD' 'Select folder'
        Invoke-OwnedDialog 'folder' 'invalid'
        Test-Sighted 'Could not apply' 'bad input surfaced'
        Test-Sighted 'Still showing' 'old selection explained'
        Test-Sighted 'ca5a25a1a604fd47' 'retained identity'
        $blocked=Find-TestControl 'Button' 'Save R0'
        $saveBlocked=($null -ne $blocked -and !$blocked.Current.IsEnabled)
        Send-TestKey 83 17
        Write-FileCheck 'blocked save' ($saveBlocked -and [TestWindow]::GetForegroundWindow() -eq $window)
        Invoke-TestCommand 'KEEP THIS' 'Keep this revision'
        $ready=Find-TestControl 'Button' 'Save R0'
        Write-FileCheck 'retained view restored' ($null -ne $ready -and $ready.Current.IsEnabled)
        Send-TestKey 79 17
        Invoke-TestCommand 'SELECT FOLD' 'Select folder'
        Invoke-OwnedDialog 'folder' 'inputs'
        Test-Sighted 'File statements' 'operator evidence applied'
        Test-Sighted $env:NTW_INPUT_LABEL 'import identity'
      }
    }
    }
    Write-View ([ordered]@{status='file-complete';suite=$env:NTW_SUITE;foreground=([TestWindow]::GetForegroundWindow() -eq $window);frame=[TestWindow]::Frame($window)})
  }catch {
    $code=$_.Exception.GetType().Name
    $line=$_.InvocationInfo.ScriptLineNumber
    $why=if($_.Exception.Message -cmatch '^[A-Za-z0-9 ./-]{1,84}$'){$_.Exception.Message}else{'Unexpected response'}
    Write-View ([ordered]@{status='file-failed';suite=$env:NTW_SUITE;phase=$script:filePhase;line=$line;error_type=$code;detail=$why})
  }
}
