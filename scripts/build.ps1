# Build, check, and package ValorantToxicTamer (Rust + WebView2).
[CmdletBinding()]
param(
    [switch]$Check,
    [switch]$CheckHotkeys,
    [switch]$Probe,
    [ValidateRange(1, 10)][int]$Runs = 5,
    [string]$InnoCompiler = $env:INNO_SETUP_COMPILER,
    [switch]$SkipInstaller
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$oldCargoHome = $env:CARGO_HOME
$oldRustupHome = $env:RUSTUP_HOME
$oldPath = $env:Path
Push-Location $root
try {
    if (Test-Path -LiteralPath '.tools/cargo/bin/cargo.exe') {
        $env:CARGO_HOME = Join-Path $root '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $root '.tools/rustup'
        $env:Path = "$(Join-Path $env:CARGO_HOME 'bin');$env:Path"
    }
    function Invoke-VttCargo {
        & cargo @args
        if ($LASTEXITCODE -ne 0) { throw "cargo $args failed ($LASTEXITCODE)" }
    }
    if (Test-Path -LiteralPath 'webui/package.json') {
        if (!(Get-Command pnpm -ErrorAction SilentlyContinue)) {
            throw 'pnpm is required to build webui/. Install Node.js and pnpm before running build.ps1.'
        }
        $modulesMarker = 'webui/node_modules/.modules.yaml'
        $needInstall = !(Test-Path -LiteralPath 'webui/node_modules') -or
            !(Test-Path -LiteralPath $modulesMarker) -or
            ((Get-Item -LiteralPath 'webui/pnpm-lock.yaml').LastWriteTimeUtc -gt (Get-Item -LiteralPath $modulesMarker).LastWriteTimeUtc)
        if ($needInstall) {
            & pnpm --dir webui install --frozen-lockfile
            if ($LASTEXITCODE -ne 0) { throw "pnpm install failed ($LASTEXITCODE)" }
        }
        if ($Check) {
            & pnpm --dir webui run check
            if ($LASTEXITCODE -ne 0) { throw "pnpm check failed ($LASTEXITCODE)" }
            & pnpm --dir webui test
            if ($LASTEXITCODE -ne 0) { throw "pnpm test failed ($LASTEXITCODE)" }
        }
        & pnpm --dir webui build
        if ($LASTEXITCODE -ne 0) { throw "pnpm build failed ($LASTEXITCODE)" }
    }
    if ($Check) {
        $python = if (Test-Path -LiteralPath '.venv\Scripts\python.exe') {
            '.\.venv\Scripts\python.exe'
        } else {
            'python'
        }
        & $python -B -X utf8 -m unittest -v scripts.test_publish_update_manifest
        if ($LASTEXITCODE -ne 0) { throw 'Update manifest script tests failed.' }
        Invoke-VttCargo fmt --all '--' --check
        Invoke-VttCargo clippy --workspace --locked --all-targets '--' -D warnings
        Invoke-VttCargo test --workspace --locked
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_txt_workflow '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_tray_workflow '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_window_layout '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_dialog_theme '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_list_navigation '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer native_search_scope '--' --ignored
    }
    if ($CheckHotkeys) {
        Invoke-VttCargo test --locked -p vtt-platform '--' --ignored
        Invoke-VttCargo test --locked -p valorant-toxic-tamer mcp_send_guard '--' --ignored
    }
    Invoke-VttCargo build --release --locked -p valorant-toxic-tamer
    $metadata = Invoke-VttCargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'valorant-toxic-tamer').version
    if ([string]::IsNullOrWhiteSpace($version)) {
        throw 'Unable to determine package version from Cargo metadata.'
    }
    $built = Get-Item -LiteralPath (Join-Path $metadata.target_directory 'release/ValorantToxicTamer.exe')
    $distDir = New-Item -ItemType Directory -Path (Join-Path $root 'dist') -Force
    $versionedExe = Join-Path $distDir.FullName "ValorantToxicTamer-v$version.exe"
    $portableExe = Join-Path $distDir.FullName 'ValorantToxicTamer.exe'
    Copy-Item -LiteralPath $built.FullName -Destination $versionedExe -Force
    Copy-Item -LiteralPath $built.FullName -Destination $portableExe -Force
    $builtHash = (Get-FileHash -LiteralPath $built.FullName).Hash
    if ($builtHash -ne (Get-FileHash -LiteralPath $versionedExe).Hash -or
        $builtHash -ne (Get-FileHash -LiteralPath $portableExe).Hash) {
        throw 'The copied executable does not match the Cargo build.'
    }
    Write-Output "$portableExe  $($built.Length) bytes"
    Write-Output "$versionedExe  $($built.Length) bytes"
    if ($Probe) {
        $dir = New-Item -ItemType Directory -Path (Join-Path $root ('artifacts/performance/rust-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff')))
        function Invoke-VttProbe($Mode, $Name, [int[]]$Dimensions = @()) {
            $out = Join-Path $dir.FullName $Name
            $arguments = @($Mode, ('"' + $out + '"')) + $Dimensions
            $process = Start-Process -FilePath $portableExe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
            if ($process.ExitCode -ne 0) { throw "Probe failed ($Mode, $out)" }
            if ($Name.EndsWith('.json')) {
                $result = Get-Content -LiteralPath $out -Raw -Encoding UTF8 | ConvertFrom-Json
                if (!$result.passed) { throw "Check failed: $out" }
                return $result
            }
            if ($Dimensions.Count -eq 3) {
                $file = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($out))
                try {
                    $file.BaseStream.Position = 18
                    if ($file.ReadInt32() -ne $Dimensions[0] -or $file.ReadInt32() -ne (-$Dimensions[1])) {
                        throw "Snapshot dimensions do not match: $out"
                    }
                } finally { $file.Dispose() }
            }
        }
        $startupReport = Invoke-VttProbe '--startup-check' 'startup.json'
        $samples = @(foreach ($i in 1..$Runs) { Invoke-VttProbe '--performance-check' "run-$i.json" })
        $median = [ordered]@{}
        foreach ($field in 'process_start_ms','startup_ms','first_frame_ms','load_20000_ms','search_ms','working_set','private_commit','hidden_private_ws','rendered_private_ws','list_private_ws','search_private_ws','click_private_ws','loaded_private_ws','released_private_ws') {
            $values = @($samples | ForEach-Object { $_.$field } | Where-Object { $null -ne $_ } | Sort-Object)
            if ($values.Count -ne $Runs) { continue }
            $mid = [int][Math]::Floor($Runs / 2)
            $median[$field] = ($values[$mid] + $values[$Runs - 1 - $mid]) / 2
        }
        $report = [ordered]@{ sha256 = $builtHash; bytes = $built.Length; runs = $Runs; median = $median; check = $startupReport }
        $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $dir.FullName 'summary.json') -Encoding UTF8
        Invoke-VttProbe '--snapshot' 'preview.bmp'
        Invoke-VttProbe '--snapshot' 'wide.bmp' @(1440, 900, 96)
        Invoke-VttProbe '--snapshot' 'dpi-150.bmp' @(1530, 1065, 144)
        $median
        Write-Output $dir.FullName
    }
    if (-not $SkipInstaller) {
        if (-not $InnoCompiler) {
            $InnoCompiler = @(
                (Join-Path $root '.tools\InnoSetup6\ISCC.exe'),
                "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
                "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
            ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        }
        if (-not $InnoCompiler) {
            throw '未找到 Inno Setup 编译器，请先运行 .\scripts\setup-inno.ps1 或设置 INNO_SETUP_COMPILER。仅构建免安装版可使用 -SkipInstaller。'
        }
        $setup = Join-Path $distDir.FullName "ValorantToxicTamer-Setup-v$version.exe"
        & $InnoCompiler /Q "/DAppVersion=$version" "/DAppExe=$portableExe" (Join-Path $root 'installer\ValorantToxicTamer.iss')
        if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $setup)) {
            throw 'Installer build failed.'
        }
        Write-Output "$setup  $((Get-Item -LiteralPath $setup).Length) bytes"
        if ($Check) {
            $python = if (Test-Path -LiteralPath '.venv\Scripts\python.exe') {
                '.\.venv\Scripts\python.exe'
            } else {
                'python'
            }
            & $python -B -X utf8 app/tests/installer_check.py $version
            if ($LASTEXITCODE -ne 0) { throw 'Installer verification failed.' }
        }
    }
} finally {
    $env:CARGO_HOME = $oldCargoHome
    $env:RUSTUP_HOME = $oldRustupHome
    $env:Path = $oldPath
    Pop-Location
}
