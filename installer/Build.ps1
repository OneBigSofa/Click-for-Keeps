#Requires -Version 7.0
param([string]$Toolchain = 'stable-x86_64-pc-windows-gnu')

$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo "+$Toolchain" build --release --locked -j 3
    if($LASTEXITCODE){throw 'App build failed'}
    $metadata=cargo "+$Toolchain" metadata --format-version 1 --no-deps --locked
    if($LASTEXITCODE){throw 'Cargo metadata failed'}
    $target=($metadata | ConvertFrom-Json).target_directory
} finally { Pop-Location }
Push-Location $PSScriptRoot
try {
    $ver='1.4.13'
    $zip="Click for Keeps $ver Windows x64.zip"
    $toolsZip='.build/wix314-binaries.zip'
    [void][IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot '.build'))
    if(!(Test-Path $toolsZip)){
        Invoke-WebRequest 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $toolsZip
    }
    if((Get-FileHash $toolsZip).Hash -ne '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31'){throw 'Unexpected WiX binaries'}
    $stage=Join-Path $PSScriptRoot ('.build/run-'+[guid]::NewGuid().ToString('N').Substring(0,8))
    [void][IO.Directory]::CreateDirectory($stage)
    Copy-Item -LiteralPath "$target/release/hancut-resident.exe" -Destination "$stage/Click for Keeps.exe"
    Copy-Item -LiteralPath "$root/Click for Keeps 사용법.txt","$root/LICENSE","$root/src/THIRD-PARTY-NOTICES.txt" -Destination $stage
    $files='Click for Keeps.exe','Click for Keeps 사용법.txt','LICENSE','THIRD-PARTY-NOTICES.txt'
    Compress-Archive -LiteralPath ($files | ForEach-Object { Join-Path $stage $_ }) -DestinationPath "$stage/$zip"
    $wix=Join-Path $stage 'wix'
    Expand-Archive -LiteralPath $toolsZip -DestinationPath $wix
    $exe=Get-Item "$stage/Click for Keeps.exe"
    if($exe.VersionInfo.ProductVersion -ne $ver -or $exe.VersionInfo.ProductName -cne 'Click for Keeps'){throw 'Unexpected app version or product name'}
    $guide=Get-Content -LiteralPath "$stage/Click for Keeps 사용법.txt" -Raw -Encoding UTF8
    $guide=$guide.Replace('압축을 풀고 Click for Keeps.exe를 실행하세요. 별도 설치는 필요 없습니다.','설치 마지막 화면에서 실행 항목을 체크한 채 마침을 누르면 앱이 한 번 열립니다. 다음에는 시작 메뉴에서 Click for Keeps를 실행하세요. 제거하려면 Windows 설정 → 앱 → 설치된 앱을 이용하세요.').Replace('배포 폴더의','설치 폴더의').Replace('English · Quick start',"English · Quick start`r`n  Leave the launch box checked and click Finish to open the app once. Open Click for Keeps from Start later. To uninstall, use Windows Settings > Apps.")
    if($guide.Contains('압축을 풀고')){throw 'Unexpected guide format'}
    Set-Content -LiteralPath "$stage/Quick Start.txt" -Value $guide -Encoding utf8BOM -NoNewline
    Add-Type -AssemblyName System.Drawing
    $ico=[Drawing.Icon]::ExtractAssociatedIcon($exe.FullName)
    $dest=[IO.File]::Create("$stage/Keeps.ico")
    try {$ico.Save($dest)} finally {$dest.Dispose();$ico.Dispose()}
    $targets=@(
        @{Culture='ko-kr';Lang='1042';Id='D4875A7C-E41B-430A-8FAF-C795B057C53C'},
        @{Culture='en-us';Lang='1033';Id='C2A8DBA4-4F4C-4954-9585-2FC441D0AD64'}
    )
    foreach($t in $targets){
        $culture=$t.Culture
        $msi="$culture.msi"
        & "$wix/candle.exe" -nologo -arch x64 "-dVer=$ver" "-dStage=$stage" "-dLang=$($t.Lang)" "-dProductId=$($t.Id)" -out "$stage/$culture.wixobj" Product.wxs
        if($LASTEXITCODE){throw 'Compiler failed'}
        & "$wix/light.exe" -nologo -spdb -ext "$wix/WixUIExtension.dll" "-cultures:$culture" -out "$stage/$msi" "$stage/$culture.wixobj"
        if($LASTEXITCODE){throw 'Linker failed'}
    }
    $setup="Click-for-Keeps-$ver-Windows-x64-Setup.exe"
    $csc=Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    & $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 "/win32icon:$stage/Keeps.ico" "/resource:$stage/ko-kr.msi,ko-kr.msi" "/resource:$stage/en-us.msi,en-us.msi" "/out:$stage/$setup" Setup.cs
    if($LASTEXITCODE){throw 'Setup compilation failed'}
    $info=(Get-Item "$stage/$setup").VersionInfo
    if($info.ProductVersion -ne $ver -or $info.ProductName -cne 'Click for Keeps'){throw 'Unexpected setup version or product name'}
    Copy-Item -LiteralPath "$stage/$setup" -Destination "../$setup"
    Copy-Item -LiteralPath "$stage/$zip" -Destination "../$zip"
    Get-FileHash -LiteralPath "../$setup","../$zip" | Format-List Hash,Path
} finally { Pop-Location }
