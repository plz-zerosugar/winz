param(
    [Parameter(Mandatory = $true)]
    [string]$ArtifactsDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$codePagesType = [System.Type]::GetType("System.Text.CodePagesEncodingProvider, System.Text.Encoding.CodePages")
if ($null -ne $codePagesType) {
    $instanceProp = $codePagesType.GetProperty("Instance")
    if ($null -ne $instanceProp) {
        [System.Text.Encoding]::RegisterProvider($instanceProp.GetValue($null))
    }
}

$manifestPath = Join-Path $ArtifactsDir "manifest.json"
if (-not (Test-Path -LiteralPath $manifestPath)) {
    throw "manifest.json not found at $manifestPath"
}

$manifestJson = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$expectedFiles = @{}
foreach ($prop in $manifestJson.files.PSObject.Properties) {
    $expectedFiles[$prop.Name] = [string]$prop.Value
}

function Assert-ExtractedTree {
    param(
        [Parameter(Mandatory = $true)][string]$ExtractRoot,
        [Parameter(Mandatory = $true)][hashtable]$Expected,
        [Parameter(Mandatory = $true)][string]$Label
    )

    $rootFull = (Resolve-Path -LiteralPath $ExtractRoot).Path.TrimEnd('\', '/')

    $dirs = Get-ChildItem -LiteralPath $rootFull -Recurse -Directory -Force
    foreach ($dir in $dirs) {
        if ($dir.Name -eq "__MACOSX") {
            throw "[$Label] forbidden macOS metadata directory found: $($dir.FullName)"
        }
        if (-not $dir.Name.IsNormalized([System.Text.NormalizationForm]::FormC)) {
            throw "[$Label] directory name is not NFC: $($dir.FullName)"
        }
    }

    $actualFiles = @{}
    $files = Get-ChildItem -LiteralPath $rootFull -Recurse -File -Force
    foreach ($file in $files) {
        $relPath = $file.FullName.Substring($rootFull.Length + 1).Replace('\', '/')
        foreach ($segment in $relPath.Split('/')) {
            if (-not $segment.IsNormalized([System.Text.NormalizationForm]::FormC)) {
                throw "[$Label] path segment is not NFC: '$segment' in '$relPath'"
            }
            if ($segment -eq ".DS_Store" -or $segment.StartsWith("._") -or $segment -eq "__MACOSX") {
                throw "[$Label] macOS metadata file leaked into extracted output: '$relPath'"
            }
        }
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $actualFiles[$relPath] = $hash
    }

    $expectedKeys = @($Expected.Keys | Sort-Object)
    $actualKeys = @($actualFiles.Keys | Sort-Object)

    if (($expectedKeys -join "`n") -ne ($actualKeys -join "`n")) {
        throw "[$Label] extracted file list mismatch.`nExpected:`n$($expectedKeys -join "`n")`nActual:`n$($actualKeys -join "`n")"
    }

    foreach ($key in $expectedKeys) {
        if ($actualFiles[$key] -ne $Expected[$key]) {
            throw "[$Label] SHA-256 mismatch for '$key': expected $($Expected[$key]), got $($actualFiles[$key])"
        }
    }

    Write-Host "PASS [$Label]: $($actualKeys.Count) files verified (exact NFC names, zero macOS metadata, SHA-256 match)"
}

$workRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("winz-win-verify-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $workRoot -Force | Out-Null

try {
    $packedUtf8 = Join-Path $ArtifactsDir "packed-utf8.zip"
    $packedCp949 = Join-Path $ArtifactsDir "packed-cp949.zip"
    $fixedDitto = Join-Path $ArtifactsDir "fixed-from-ditto.zip"

    # 1. packed-utf8.zip via PowerShell Expand-Archive
    $dest1 = Join-Path $workRoot "utf8-expand-archive"
    Expand-Archive -LiteralPath $packedUtf8 -DestinationPath $dest1 -Force
    Assert-ExtractedTree -ExtractRoot $dest1 -Expected $expectedFiles -Label "packed-utf8 / Expand-Archive"

    # 2. packed-utf8.zip via .NET ZipFile (default encoding)
    $dest2 = Join-Path $workRoot "utf8-dotnet-zipfile"
    [System.IO.Compression.ZipFile]::ExtractToDirectory($packedUtf8, $dest2)
    Assert-ExtractedTree -ExtractRoot $dest2 -Expected $expectedFiles -Label "packed-utf8 / .NET ZipFile"

    # 3. fixed-from-ditto.zip via PowerShell Expand-Archive
    $dest3 = Join-Path $workRoot "ditto-fixed-expand-archive"
    Expand-Archive -LiteralPath $fixedDitto -DestinationPath $dest3 -Force
    Assert-ExtractedTree -ExtractRoot $dest3 -Expected $expectedFiles -Label "fixed-from-ditto / Expand-Archive"

    # 4. fixed-from-ditto.zip via .NET ZipFile (default encoding)
    $dest4 = Join-Path $workRoot "ditto-fixed-dotnet-zipfile"
    [System.IO.Compression.ZipFile]::ExtractToDirectory($fixedDitto, $dest4)
    Assert-ExtractedTree -ExtractRoot $dest4 -Expected $expectedFiles -Label "fixed-from-ditto / .NET ZipFile"

    # 5. packed-cp949.zip via .NET ZipFile with code page 949 (Korean Windows CP949)
    $dest5 = Join-Path $workRoot "cp949-dotnet-zipfile"
    $cp949 = [System.Text.Encoding]::GetEncoding(949)
    [System.IO.Compression.ZipFile]::ExtractToDirectory($packedCp949, $dest5, $cp949)
    Assert-ExtractedTree -ExtractRoot $dest5 -Expected $expectedFiles -Label "packed-cp949 / .NET ZipFile (CP949)"

    # 6. 7-Zip (7z.exe) on UTF-8 archives (preinstalled on GitHub windows-latest)
    $sevenZipCmd = Get-Command "7z.exe" -ErrorAction SilentlyContinue
    $sevenZipExe = if ($null -ne $sevenZipCmd) {
        $sevenZipCmd.Source
    } elseif (Test-Path -LiteralPath "C:\Program Files\7-Zip\7z.exe") {
        "C:\Program Files\7-Zip\7z.exe"
    } else {
        $null
    }

    if ($null -ne $sevenZipExe) {
        $dest6 = Join-Path $workRoot "utf8-7zip"
        New-Item -ItemType Directory -Path $dest6 -Force | Out-Null
        & $sevenZipExe x -y "-o$dest6" $packedUtf8 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "7z.exe failed extracting packed-utf8.zip with exit code $LASTEXITCODE"
        }
        Assert-ExtractedTree -ExtractRoot $dest6 -Expected $expectedFiles -Label "packed-utf8 / 7-Zip"

        $dest7 = Join-Path $workRoot "ditto-fixed-7zip"
        New-Item -ItemType Directory -Path $dest7 -Force | Out-Null
        & $sevenZipExe x -y "-o$dest7" $fixedDitto | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "7z.exe failed extracting fixed-from-ditto.zip with exit code $LASTEXITCODE"
        }
        Assert-ExtractedTree -ExtractRoot $dest7 -Expected $expectedFiles -Label "fixed-from-ditto / 7-Zip"
    }
}
finally {
    if (Test-Path -LiteralPath $workRoot) {
        Remove-Item -LiteralPath $workRoot -Recurse -Force
    }
}
