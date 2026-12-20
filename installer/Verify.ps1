# Use an administrative image to exercise MSI extraction without installing this product.
$ErrorActionPreference='Stop'
$dir=Split-Path -Parent $PSScriptRoot
$testRoot=Join-Path $PSScriptRoot ('.build/test-'+[guid]::NewGuid().ToString('N').Substring(0,8))
$ver='1.4.14'
Expand-Archive -LiteralPath "$dir/Click for Keeps $ver Windows x64.zip" -DestinationPath "$testRoot/portable"
$setup=Get-Item "$dir/Click-for-Keeps-$ver-Windows-x64-Setup.exe"
$assembly=[Reflection.Assembly]::Load([IO.File]::ReadAllBytes($setup.FullName))
$setupType=$assembly.GetType('Setup',$true)
$select=$setupType.GetMethod('Package',[Reflection.BindingFlags]'Static,NonPublic')
foreach($langID in 1042,1033,1041,1036,0){
    $expected=if($langID -eq 1042){'ko-kr.msi'}else{'en-us.msi'}
    if($select.Invoke($null,@([uint16]$langID)) -ne $expected){throw "Installer language mismatch: $langID"}
}
$uiLang=$setupType.GetMethod('GetUserDefaultUILanguage',[Reflection.BindingFlags]'Static,NonPublic').Invoke($null,$null)
"Windows UI language ID: $uiLang -> "+$select.Invoke($null,@($uiLang))
$installer=New-Object -ComObject WindowsInstaller.Installer
foreach ($lang in 'ko-kr','en-us') {
    $stream=$assembly.GetManifestResourceStream("$lang.msi")
    $target=[IO.File]::Open("$testRoot/$lang.msi",'CreateNew')
    try{$stream.CopyTo($target)}finally{$target.Dispose();$stream.Dispose()}
    $msi=Get-Item "$testRoot/$lang.msi"
    $db=$installer.OpenDatabase($msi.FullName,0)
    $view=$db.OpenView('SELECT `Property`,`Value` FROM `Property`')
    $view.Execute()
    $props=@{}
    while($row=$view.Fetch()){$props[$row.StringData(1)]=$row.StringData(2)}
    $view.Close()
    $view=$db.OpenView('SELECT `Action`,`Sequence` FROM `InstallUISequence`')
    $view.Execute()
    $sequence=@{}
    while($row=$view.Fetch()){$sequence[$row.StringData(1)]=$row.IntegerData(2)}
    $view.Close()
    if(!$sequence.KeepsWelcome -or $sequence.KeepsWelcome -ge $sequence.CostFinalize){throw 'Shortcut selection must precede costing'}
    foreach($kind in 'Desktop','Startup'){
        $choice="Want$kind"
        $flag=$kind.ToUpperInvariant()+'SHORTCUT'
        if($props[$choice] -ne '1'){throw "$kind must start checked"}
        $view=$db.OpenView("SELECT `Property` FROM `Control` WHERE `Dialog_`='KeepsWelcome' AND `Control`='$kind' AND `Type`='CheckBox'")
        $view.Execute()
        if($view.Fetch().StringData(1) -cne $choice){throw "$kind checkbox missing"}
        $view.Close()
        $view=$db.OpenView("SELECT `Condition`,`Argument` FROM `ControlEvent` WHERE `Dialog_`='KeepsWelcome' AND `Control_`='Install' AND `Event`='[$flag]'")
        $view.Execute()
        $row=$view.Fetch()
        if($row.StringData(1) -cne ($choice+' = "1"') -or $row.StringData(2) -ne '1'){throw "$kind checkbox event mismatch"}
        $view.Close()
        $view=$db.OpenView("SELECT `Condition` FROM `Component` WHERE `Component`='${kind}Link'")
        $view.Execute()
        if($view.Fetch().StringData(1) -cne ($flag+' = "1"')){throw "$kind component condition mismatch"}
        $view.Close()
        $view=$db.OpenView("SELECT `Directory_`,`Target`,`Arguments` FROM `Shortcut` WHERE `Component_`='${kind}Link'")
        $view.Execute()
        $row=$view.Fetch()
        $arg=if($kind -eq 'Startup'){'--startup'}else{''}
        if($row.StringData(1) -cne "${kind}Folder" -or $row.StringData(2) -cne '[INSTALLFOLDER]Click for Keeps.exe' -or $row.StringData(3) -cne $arg){throw "$kind target mismatch"}
        $view.Close()
        "$lang verified: $kind checked, conditional, correct target"
    }
    $expected=if($lang -eq 'ko-kr'){'1042'}else{'1033'}
    if($props.ProductLanguage -ne $expected -or $props.ProductVersion -ne $ver -or $props.ProductName -cne 'Click for Keeps'){throw 'MSI language, version or product name mismatch'}
    $view=$db.OpenView('SELECT `UpgradeCode`,`VersionMax`,`Language` FROM `Upgrade` WHERE `ActionProperty` = ''WIX_UPGRADE_DETECTED''')
    $view.Execute()
    $row=$view.Fetch()
    if($row.StringData(1) -ne '{04B4176D-3E5C-489F-A0F9-A3853C41174F}' -or $row.StringData(2) -ne $ver -or $row.StringData(3)){throw 'Previous language versions must both upgrade'}
    $view.Close()
    $view=$db.OpenView('SELECT `Text` FROM `Control` WHERE `Dialog_` = ''KeepsWelcome'' AND `Control` = ''Install''')
    $view.Execute()
    $button=$view.Fetch().StringData(1)
    $expected=if($lang -eq 'ko-kr'){'설치'}else{'Install'}
    if($button -ne $expected){throw "Unexpected button: $button"}
    $view.Close()
    $label=if($lang -eq 'ko-kr'){'설치 후 Click for Keeps 실행'}else{'Launch Click for Keeps after installation'}
    if($props.WIXUI_EXITDIALOGOPTIONALCHECKBOX -ne '1' -or $props.WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT -cne $label){throw 'Launch checkbox text or default mismatch'}
    $view=$db.OpenView('SELECT `Sequence` FROM `InstallUISequence` WHERE `Action` = ''ExitDialog''')
    $view.Execute()
    $row=$view.Fetch()
    if(!$row -or $row.IntegerData(1) -ne -1){throw 'Missing successful-installation dialog'}
    $view.Close()
    $view=$db.OpenView('SELECT `Type` FROM `Control` WHERE `Dialog_` = ''ExitDialog'' AND `Property` = ''WIXUI_EXITDIALOGOPTIONALCHECKBOX''')
    $view.Execute()
    $row=$view.Fetch()
    if(!$row -or $row.StringData(1) -ne 'CheckBox'){throw 'Launch checkbox missing on Finish page'}
    $view.Close()
    $view=$db.OpenView('SELECT `Type`,`Source` FROM `CustomAction` WHERE `Action` = ''LaunchKeeps''')
    $view.Execute()
    $row=$view.Fetch()
    if(!$row -or $row.StringData(2) -ne 'KeepsExe' -or $row.IntegerData(1) -ne 210){throw 'Unexpected executable or launch type'}
    $view.Close()
    $view=$db.OpenView('SELECT `Argument`,`Condition`,`Ordering` FROM `ControlEvent` WHERE `Dialog_` = ''ExitDialog'' AND `Control_` = ''Finish'' AND `Event` = ''DoAction''')
    $view.Execute()
    $row=$view.Fetch()
    if(!$row -or $row.StringData(1) -ne 'LaunchKeeps' -or $row.StringData(2) -ne 'WIXUI_EXITDIALOGOPTIONALCHECKBOX = "1" AND NOT Installed AND NOT REMOVE AND NOT REBOOTREQUIRED' -or $row.IntegerData(3) -ge 999){throw 'Finish must launch only when checked on a new install'}
    $view.Close()
    "$lang verified: $button, $ver, upgrade from either language, checked: $label"
    $out=Join-Path $testRoot $lang
    $log=Join-Path $testRoot "$lang.log"
    $argsMsi='/a "{0}" /qn /norestart TARGETDIR="{1}" /L*v "{2}"' -f $msi.FullName,$out,$log
    $proc=Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $argsMsi -WindowStyle Hidden -PassThru -Wait
    if($proc.ExitCode -ne 0){throw "MSI extraction failed: $($proc.ExitCode). See $log"}
    foreach($name in 'Click for Keeps.exe','LICENSE','THIRD-PARTY-NOTICES.txt','Quick Start.txt'){
        $file=@(Get-ChildItem -LiteralPath $out -Recurse -File -Filter $name)
        if($file.Count -ne 1){throw "Missing or duplicate: $name"}
        if($name -eq 'Quick Start.txt'){
            $content=Get-Content -LiteralPath $file[0].FullName -Raw -Encoding utf8
            foreach($phrase in '앱이 한 번 열립니다','시작 메뉴에서','Open Click for Keeps from Start','위아래로 스크롤','Scroll up or down','휠을 누른 채','Hold down the mouse wheel'){
                if(!$content.Contains($phrase)){throw "Guide mismatch: $phrase"}
            }
        }else{
            if((Get-FileHash $file[0].FullName).Hash -ne (Get-FileHash "$testRoot/portable/$name").Hash){throw "Hash mismatch: $name"}
        }
        "$lang verified: $name ($($file[0].Length) bytes)"
    }
}
