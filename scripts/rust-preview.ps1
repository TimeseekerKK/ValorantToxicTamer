# Build the isolated Windows preview without changing the Python distribution.
[CmdletBinding()]
param(
    [switch]$Check,
    [switch]$ComparePython,
    [switch]$CheckHotkeys,
    [switch]$Package,
    [switch]$Installer,
    [switch]$Probe,
    [ValidateRange(1,10)][int]$Runs = 5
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
    function Invoke-PreviewCargo {
        & cargo @args
        if ($LASTEXITCODE -ne 0) { throw "cargo $args failed ($LASTEXITCODE)" }
    }
    if (Test-Path -LiteralPath 'webui/package.json') {
        if (!(Get-Command pnpm -ErrorAction SilentlyContinue)) {
            throw 'pnpm is required to build webui/. Install Node.js and pnpm before running rust-preview.ps1.'
        }
        if (!(Test-Path -LiteralPath 'webui/node_modules')) {
            & pnpm --dir webui install --frozen-lockfile
            if ($LASTEXITCODE -ne 0) { throw "pnpm install failed ($LASTEXITCODE)" }
        }
        if ($Check) {
            & pnpm --dir webui run check
            if ($LASTEXITCODE -ne 0) { throw "pnpm check failed ($LASTEXITCODE)" }
        }
        & pnpm --dir webui build
        if ($LASTEXITCODE -ne 0) { throw "pnpm build failed ($LASTEXITCODE)" }
    }
    if ($Check) {
        Invoke-PreviewCargo fmt --all '--' --check
        Invoke-PreviewCargo clippy --workspace --locked --all-targets '--' -D warnings
        Invoke-PreviewCargo test --workspace --locked
        Invoke-PreviewCargo test --locked -p vtt-preview native_txt_workflow '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview native_tray_workflow '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview native_window_layout '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview native_dialog_theme '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview native_list_navigation '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview native_search_scope '--' --ignored
    }
    if ($ComparePython) {
        Invoke-PreviewCargo test --locked -p vtt-storage --test python_reference '--' --ignored
    }
    if ($CheckHotkeys) {
        Invoke-PreviewCargo test --locked -p vtt-platform '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview mcp_send_guard '--' --ignored
    }
    Invoke-PreviewCargo build --release --locked -p vtt-preview
    $metadata = Invoke-PreviewCargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
    $built = Get-Item -LiteralPath (Join-Path $metadata.target_directory 'release/vtt-preview.exe')
    $previewDir = New-Item -ItemType Directory -Path (Join-Path $root 'dist/rust-preview') -Force
    $output = Join-Path $previewDir.FullName 'vtt-preview.exe'
    Copy-Item -LiteralPath $built.FullName -Destination $output -Force
    $exe = Get-Item -LiteralPath $output
    if ((Get-FileHash -LiteralPath $built.FullName).Hash -ne (Get-FileHash -LiteralPath $exe.FullName).Hash) {
        throw 'The preview executable does not match the Cargo build.'
    }
    Write-Output "$($exe.FullName)  $($exe.Length) bytes"
    if ($ComparePython) {
        Invoke-PreviewCargo test --locked -p vtt-preview mcp_interop '--' --ignored
        Invoke-PreviewCargo test --locked -p vtt-preview rust_update_handoff '--' --ignored
        & .\.venv\Scripts\python.exe -B -X utf8 app/tests/update_check.py $exe.FullName
        if ($LASTEXITCODE -ne 0) { throw 'Update protocol comparison failed.' }
    }
    if ($Probe) {
        $dir = New-Item -ItemType Directory -Path (Join-Path $root ('artifacts/performance/rust-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff')))
        function Invoke-PreviewProbe($Mode, $Name, [int[]]$Dimensions = @()) {
            $out = Join-Path $dir.FullName $Name
            $arguments = @($Mode, ('"' + $out + '"')) + $Dimensions
            $process = Start-Process -FilePath $exe.FullName -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
            if ($process.ExitCode -ne 0) { throw "Preview probe failed ($Mode, $out)" }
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
        $startupReport = Invoke-PreviewProbe '--startup-check' 'startup.json'
        $samples = @(foreach ($i in 1..$Runs) { Invoke-PreviewProbe '--performance-check' "run-$i.json" })
        $median = [ordered]@{}
        foreach ($field in 'process_start_ms','startup_ms','first_frame_ms','load_20000_ms','search_ms','working_set','private_commit','hidden_private_ws','rendered_private_ws','list_private_ws','search_private_ws','click_private_ws','loaded_private_ws','released_private_ws') {
            $values = @($samples | ForEach-Object { $_.$field } | Where-Object { $null -ne $_ } | Sort-Object)
            if ($values.Count -ne $Runs) { continue }
            $mid = [int][Math]::Floor($Runs / 2)
            $median[$field] = ($values[$mid] + $values[$Runs - 1 - $mid]) / 2
        }
        $report = [ordered]@{ sha256 = (Get-FileHash -LiteralPath $exe.FullName).Hash; bytes = $exe.Length; runs = $Runs; median = $median; check = $startupReport }
        $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $dir.FullName 'summary.json') -Encoding UTF8
        Invoke-PreviewProbe '--snapshot' 'preview.bmp'
        Invoke-PreviewProbe '--snapshot' 'wide.bmp' @(1440, 900, 96)
        Invoke-PreviewProbe '--snapshot' 'dpi-150.bmp' @(1530, 1065, 144)
        $median
        Write-Output $dir.FullName
    }
    if ($Package) {
        # Never archive the directory. It may contain the user's rust-data.
        $files = @($exe.FullName, (Join-Path $root 'docs/rust-preview.md'), (Join-Path $root 'LICENSE'))
        $zip = Join-Path $root 'dist/ValorantToxicTamer-rust-preview.zip'
        Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
        try {
            if ($archive.Entries.Count -ne $files.Count) { throw 'Unexpected ZIP content.' }
            foreach ($file in $files) {
                $entry = $archive.GetEntry([System.IO.Path]::GetFileName($file))
                if (!$entry) { throw "Missing ZIP member: $file" }
                $stream = $entry.Open()
                try {
                    if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $file).Hash) {
                        throw "ZIP verification failed: $file"
                    }
                } finally { $stream.Dispose() }
            }
        } finally { $archive.Dispose() }
        $hash = (Get-FileHash -LiteralPath $zip).Hash
        "$hash  $([System.IO.Path]::GetFileName($zip))" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
        Write-Output "$zip  SHA256 $hash"
    }
    if ($Installer) {
        $compiler = Join-Path $root '.tools/InnoSetup6/ISCC.exe'
        if (!(Test-Path -LiteralPath $compiler)) { throw 'Run scripts/setup-inno.ps1 first.' }
        $version = ($metadata.packages | Where-Object name -eq 'vtt-preview').version
        $setup = Join-Path $root 'dist/ValorantToxicTamer-rust-preview-Setup.exe'
        & $compiler /Q "/DPreviewVersion=$version" (Join-Path $root 'installer/RustPreview.iss')
        if ($LASTEXITCODE -ne 0) { throw 'Rust preview installer build failed.' }
        if ($Check) {
            & .\.venv\Scripts\python.exe -B -X utf8 app/tests/installer_check.py $version
            if ($LASTEXITCODE -ne 0) { throw 'Rust preview installer smoke test failed.' }
        }
        $hash = (Get-FileHash -LiteralPath $setup).Hash
        "$hash  $([System.IO.Path]::GetFileName($setup))" | Set-Content -LiteralPath "$setup.sha256" -Encoding ascii
        Write-Output "$setup  SHA256 $hash"
    }
} finally {
    $env:CARGO_HOME = $oldCargoHome
    $env:RUSTUP_HOME = $oldRustupHome
    $env:Path = $oldPath
    Pop-Location
}
