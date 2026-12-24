# Operate only application-owned synthetic views on the disposable desktop.
if ($env:GITHUB_REPOSITORY_ID -cne '1509603043' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:NTW_SUITE -cne 'study' -or $stage -notin @('S2','S3','S4') -or $proc.HasExited -or
    $spot -cne "C:\ntw-$stage-verified\e\software") {throw 'Isolated study window required'}

function Get-StudyItems {
    if([TestWindow]::FindApp($proc.Id) -ne $window -or [TestWindow]::GetForegroundWindow() -ne $window){throw 'Lost app'}
    $tree=[Windows.Automation.AutomationElement]::FromHandle($window)
    if($tree.Current.ProcessId -ne $proc.Id -or $tree.Current.Name -cne 'Network Twin'){throw 'Wrong process'}
    return $tree.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function Get-StudyButton([string]$Name) {
    $until=[DateTime]::UtcNow.AddSeconds(8)
    do {
        $found=@()
        foreach($el in @(Get-StudyItems)){
           try{
               $v=$el.Current
               if($v.ProcessId -eq $proc.Id -and $v.IsEnabled -and
                  $v.ControlType.ProgrammaticName -ceq 'ControlType.Button' -and
                  (([string]$v.Name -replace '\s+',' ').Trim()) -ceq $Name){
                   $found+=$el
               }
           }catch [Windows.Automation.ElementNotAvailableException]{}
        }
        if($found.Count -eq 1){return $found[0]}
        if($found.Count -gt 1){throw 'Ambiguous button'}
        Start-Sleep -Milliseconds 350
    }while([DateTime]::UtcNow -lt $until)
    throw 'No enabled button'
}

function Invoke-StudyChoice([string]$Area,[string]$Name,[string[]]$Expected){
    $step='target'
    try{
        $item=Get-StudyButton $Name
        $step='focus'
        $item.SetFocus()
        $limit=[Datetime]::UtcNow.AddSeconds(3)
        do{
            Start-Sleep -Milliseconds 300
            $target=[Windows.Automation.AutomationElement]::FocusedElement
            if($null -ne $target -and $target.Current.ProcessId -eq $proc.Id -and
               $target.Current.HasKeyboardFocus -and $target.Current.IsEnabled -and
               $target.Current.ControlType.ProgrammaticName -ceq 'ControlType.Button' -and
               (([string]$target.Current.Name -replace '\s+',' ').Trim()) -ceq $Name){
                break
            }
            $target=$null
        }while([datetime]::UtcNow -lt $limit)
        if($null -eq $target){throw 'Focus unavailable'}
        Start-Sleep -Milliseconds 390
        $current=$target.Current
        $b=$current.BoundingRectangle
        $off=$current.IsOffscreen
        $ring=@([TestWindow]::EdgeColors($window,[int]$b.X,[int]$b.Y,[int]$b.Width,[int]$b.Height))
        $step='activate'
        if(!$current.HasKeyboardFocus -or !$current.IsEnabled -or ![TestWindow]::Press($window,$proc.Id,13,0)){
            throw 'Key not sent'
        }
        $step='applied'
        $until=[DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 680
            $shown=@()
            $empty=@()
            $named=0
            foreach($el in @(Get-StudyItems)){
                try{
                    $v=$el.Current
                    if($v.ProcessId -ne $proc.Id){continue}
                    $text=([string]$v.Name -replace '\s+',' ').Trim()
                    $role=$v.ControlType.ProgrammaticName.Split('.')[-1]
                    if($role -eq 'Text' -and $text -cin $Expected){$shown+=$text}
                    if($v.IsEnabled -and $v.IsKeyboardFocusable){
                        if(!$text){
                           $box=$v.BoundingRectangle
                           $empty+=[ordered]@{role=$role;rect=@([int]$box.X,[int]$box.Y,[int]$box.Width,[int]$box.Height)}
                        }else{$named++}
                    }
                }catch [Windows.Automation.ElementNotAvailableException]{}
            }
            if($shown.Count -gt 0){break}
        }while([DateTime]::UtcNow -lt $until)
        $frame=[TestWindow]::Frame($window)
        Write-View ([ordered]@{status='study';area=$Area;requested=$Name;observed=$shown;edge=$ring;
          rect=@([int]$b.X,[int]$b.Y,[int]$b.Width,[int]$b.Height);off=$off;
          named=$named;missing=@($empty|Select-Object -First 12);frame=$frame;confirmed=($shown.Count -gt 0)})
    }catch{
        Write-View ([ordered]@{status='study';area=$Area;requested=$Name;confirmed=$false;step=$step;exception=$_.Exception.GetType().Name;at=$_.InvocationInfo.ScriptLineNumber})
    }
}
Start-Sleep -Milliseconds 1400
$index=ConvertFrom-Json '{"S2":["Translation path","Compare policies","Restore policy","Decision strategy","Orders incident","Request timeline","Connection reuse","Joint capacity","Service delivery","Work order","Flow forecast"],"S3":["Cohort comparison","Saved questions","Inventory and intent","Port moves","Shared resources","Transitions","Decision strategy","Waves and recovery","Service history","Incident history","Guided investigation","Recipient ledger","Change review"],"S4":["Incident review","Recovery clock","Inventory cuts","Reader profiles","Operation receipts","Service evidence","Signal history","Coverage priorities","Cloud and receivers","Minimal replay","Client journeys"]}'
if($stage -eq 'S4'){
    foreach($item in $index.S4){
        Invoke-StudyChoice 'S4' $item @($item)
    }
}else{
    if($stage -eq 'S3'){
        foreach($item in $index.S3){
            $answers=@($item)
            if($item -eq 'Transitions'){$answers=@('Checkpoints only','Continuous protection')}
            if($item -eq 'Decision strategy'){$answers=@('Decision strategy','Single attempt','Fixed action','Action robustness','Possible outcome')}
            Invoke-StudyChoice 'S3' $item $answers
        }
        Invoke-StudyChoice 'route' 'S2 Explain' @('S2 / EXPLAIN')
    }else{
        foreach($item in $index.S2){
            Invoke-StudyChoice 'S2' $item @($item)
        }
    }
}
Write-View ([ordered]@{status='study-finished';stage=$stage;foreground=([TestWindow]::GetForegroundWindow() -eq $window)})
