param([switch]$Installer)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

# Avoid embedding the builder's profile and checkout in release diagnostics.
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $flags = @()
    if ($oldFlags) { $flags += $oldFlags }
    elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Trim() -split '\s+' }
    $flags += "--remap-path-prefix=$PSScriptRoot=luma"
    if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$env:CARGO_HOME=cargo" }
    $flags += "--remap-path-prefix=$HOME=home"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Cargo build failed' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}

$meta = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Cannot read Cargo metadata' }

$out = Join-Path $PSScriptRoot 'dist\Luma'
$helpers = Join-Path $out 'tools'
$cache = Join-Path $PSScriptRoot 'build\rust-tools'
New-Item -ItemType Directory -Force -Path $helpers,$cache | Out-Null
$yt = Join-Path $cache 'yt-dlp_2026.12.12_win.zip'
$sha = '838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7'
if (!(Test-Path -LiteralPath $yt)) {
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_win.zip' -OutFile $yt
}
function Assert-PlayerToolHash([string]$Path, [string]$Digest, [string]$Version) {
    $file = [IO.File]::OpenRead($Path)
    $algorithm = [Security.Cryptography.SHA256]::Create()
    try {
        $actual = [BitConverter]::ToString($algorithm.ComputeHash($file)).Replace('-', '')
        if ($actual -ne $Digest) { throw "Unexpected SHA256 for $Path. Expected $Version ($Digest)" }
    } finally {
        $file.Dispose()
        $algorithm.Dispose()
    }
}
Assert-PlayerToolHash $yt $sha 'yt-dlp 2026.12.12'
# The SDK shim loads an existing Evergreen Runtime. Never install or fetch a browser.
$shim = 'WebView2Loader.dll'
$sdkRoot = if ($env:NUGET_PACKAGES) { $env:NUGET_PACKAGES } else { Join-Path $HOME '.nuget\packages' }
$loader = @(
    (Join-Path $cache "webview2-1.0.4443.33\$shim")
    (Join-Path $cache $shim)
    (Join-Path $sdkRoot "microsoft.web.webview2\1.0.4443.33\runtimes\win-x64\native\$shim")
    (Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\Markdown\runtimes\win-x64\native\$shim")
) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (!$loader) { throw "Provide Microsoft.Web.WebView2 1.0.4443.33 x64 $shim in $cache" }
Assert-PlayerToolHash $loader 'dd047a017443d2464760e48a135908e95a87d4b2a08e12e2b60ce54d94596044' 'WebView2 SDK 1.0.4443.33 x64'
Copy-Item -LiteralPath $loader -Destination (Join-Path $helpers $shim) -Force
$tools = @{
    'ffmpeg.exe' = @('ed8f66cb877087a96f5bbb40a2944f0e764f2ad8870d5cb647360d912e62bc07', 'FFmpeg 9.1 essentials_build (Gyan)', 'ffmpeg-9.1')
    'deno.exe' = @('428008ea031e5de664a50d321e1f628bde45d6d40d333e861868b1af412340b2', 'Deno 2.9.10 x86_64-pc-windows-msvc', 'deno-2.9.10')
}
foreach ($name in 'ffmpeg.exe','deno.exe') {
    # Keep versioned binaries beside older caches for reproducible offline builds.
    $source = Join-Path (Join-Path $cache $tools[$name][2]) $name
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { $source = Join-Path $cache $name }
    if (!(Test-Path -LiteralPath $source)) {
        $source = (Get-Command $name -CommandType Application | Select-Object -First 1).Source
    }
    Assert-PlayerToolHash $source $tools[$name][0] $tools[$name][1]
    Copy-Item -LiteralPath $source -Destination (Join-Path $helpers $name) -Force
}
# The official folder build avoids extracting a Python runtime on every lookup.
# Generate both file lists from the pinned archive, never from a live player folder.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$bundle = [IO.Compression.ZipFile]::OpenRead($yt)
try {
    $ytFiles = foreach ($entry in $bundle.Entries) {
        if (!$entry.Name) { continue }
        $path = $entry.FullName
        if ($path -notmatch '^(yt-dlp\.exe|_internal/[\w./+-]+)$' -or $path.Contains('..')) {
            throw "Unexpected yt-dlp archive member $path"
        }
        $dest = Join-Path $helpers $path
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $true)
        "tools/$path"
    }
} finally {
    $bundle.Dispose()
}
Copy-Item -LiteralPath (Join-Path $meta.target_directory 'release\luma.exe') -Destination (Join-Path $out 'luma.exe') -Force
$guide = 'Гайд.html'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot "guide\$guide") -Destination $out -Force
Write-Host "Portable build in $out"

# Archive only distribution files. The portable folder may already contain
# a user's playlists, settings, log and Twitch token.
$version = $meta.packages[0].version
$archive = Join-Path $PSScriptRoot "dist\Luma_Portable_$version.zip"
$stream = [IO.File]::Create("$archive.tmp")
try {
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $files = @('luma.exe',$guide,'tools/ffmpeg.exe','tools/deno.exe',"tools/$shim") + $ytFiles
        foreach ($file in $files) {
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, (Join-Path $out $file), "Luma/$file"
            ) | Out-Null
        }
    } finally {
        $zip.Dispose()
    }
} finally {
    $stream.Dispose()
}
Move-Item -LiteralPath "$archive.tmp" -Destination $archive -Force
Write-Host "Portable ZIP in $archive"

if ($Installer) {
    $iscc = Join-Path $HOME 'AppData\Local\Programs\Inno Setup 6\ISCC.exe'
    if (!(Test-Path -LiteralPath $iscc)) { $iscc = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }
    if (!(Test-Path -LiteralPath $iscc)) { throw 'Inno Setup 6 is required' }
    $ytFiles | ForEach-Object {
        $path = $_.Replace('/', '\')
        'Source: "{#SrcDir}\' + $path + '"; DestDir: "{app}\' + [IO.Path]::GetDirectoryName($path) + '"; Flags: ignoreversion'
    } | Set-Content -LiteralPath (Join-Path $cache 'yt-dlp-files.iss') -Encoding UTF8
    & $iscc '/Q' "/DAppVersion=$version" installer.iss
    if ($LASTEXITCODE) { throw 'Inno Setup failed' }
    Write-Host "Installer in dist\Luma_Setup_$version.exe"
}
