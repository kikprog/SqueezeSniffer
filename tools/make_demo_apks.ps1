# Generates two synthetic demo APKs (demo_v1.apk, demo_v2.apk) for testing /
# demoing SqueezeSniffer, including diff mode. All content is artificial (no real
# game assets). Structure mirrors a real Unreal Android build:
#   APK (zip) -> assets/main.obb.png (zip, pak STORED) -> Game/Content/Paks/*.pak (real zlib pak)
#                                                       + loose files (Engine/, Movies/, AssetRegistry)
#
# Zips are built via `squeezesniffer --pack` so the OBB/pak entries are truly STORED
# (.NET's CompressionLevel.NoCompression still writes Deflate level 0, which our reader
# rejects -- matching real Unreal APKs that store the OBB).
#
# v2 vs v1: tex_car grows, track.uexp shrinks, ambient.wem removed, desert map added,
#           AssetRegistry grows, outro movie added.
#
# Usage:  powershell -ExecutionPolicy Bypass -File tools\make_demo_apks.ps1

param(
    [string]$UnrealPak = 'C:\WorkApps\UE\Offroad_UE_5.5\Engine\Binaries\Win64\UnrealPak.exe',
    [string]$Squeeze = 'target\debug\squeezesniffer.exe',
    [double]$Scale = 0.2,
    [string]$OutDir = (Get-Location).Path
)

$ErrorActionPreference = 'Stop'

# Write a file of $sizeMB with a $randFrac fraction of incompressible random bytes
# (rest zero, i.e. highly compressible). Deterministic per size.
function New-DataFile([string]$path, [double]$sizeMB, [double]$randFrac) {
    $size = [int]($sizeMB * 1MB)
    $buf = New-Object byte[] $size
    $randBytes = [int]($size * $randFrac)
    if ($randBytes -gt 0) {
        $r = New-Object byte[] $randBytes
        (New-Object System.Random(1234)).NextBytes($r)
        [Array]::Copy($r, 0, $buf, 0, $randBytes)
    }
    $dir = Split-Path $path
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    [IO.File]::WriteAllBytes($path, $buf)
}

function Build-Apk([string]$tag, $pakSpec, $looseSpec, [string]$apkPath) {
    $stage = Join-Path $env:TEMP "ssdemo_$tag"
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $stage | Out-Null
    $src = Join-Path $stage 'src'
    New-Item -ItemType Directory -Force $src | Out-Null

    # 1. pak source files + response, packed by UnrealPak (real zlib V11 pak)
    $respLines = @()
    foreach ($f in $pakSpec) {
        $sp = Join-Path $src ($f.dest -replace '/', '\')
        New-DataFile $sp ($f.mb * $Scale) $f.rand
        $respLines += ('"' + $sp + '" "../../../' + $f.dest + '"')
    }
    $resp = Join-Path $stage 'resp.txt'
    $respLines | Set-Content -Encoding ascii $resp
    $pak = Join-Path $stage 'Game-Android.pak'
    & $UnrealPak $pak "-Create=$resp" -compress -compressionformats=Zlib | Out-Null
    if (-not (Test-Path $pak)) { throw "UnrealPak failed for $tag" }

    # 2. OBB zip: pak STORED + loose files DEFLATE  (built via our --pack)
    $obbSpec = @("STORE`tGame/Content/Paks/Game-Android.pak`t$pak")
    foreach ($l in $looseSpec) {
        $lp = Join-Path $src ('loose_' + ($l.dest -replace '[\\/:]', '_'))
        New-DataFile $lp ($l.mb * $Scale) $l.rand
        $obbSpec += "DEFLATE`t$($l.dest)`t$lp"
    }
    $obbSpecFile = Join-Path $stage 'obb.spec'
    $obbSpec | Set-Content -Encoding ascii $obbSpecFile
    $obb = Join-Path $stage 'main.obb'
    & $Squeeze --pack $obbSpecFile $obb | Out-Null
    if (-not (Test-Path $obb)) { throw "OBB pack failed for $tag" }

    # 3. APK zip: assets/main.obb.png STORED + dummy manifest
    $manifest = Join-Path $stage 'AndroidManifest.xml'
    Set-Content -Encoding ascii $manifest '<manifest package="com.demo.squeeze"/>'
    $apkSpec = @("STORE`tassets/main.obb.png`t$obb", "DEFLATE`tAndroidManifest.xml`t$manifest")
    $apkSpecFile = Join-Path $stage 'apk.spec'
    $apkSpec | Set-Content -Encoding ascii $apkSpecFile
    if (Test-Path $apkPath) { Remove-Item $apkPath }
    & $Squeeze --pack $apkSpecFile $apkPath | Out-Null
    if (-not (Test-Path $apkPath)) { throw "APK pack failed for $tag" }

    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    '{0}  ->  {1:N1} MB' -f (Split-Path $apkPath -Leaf), ((Get-Item $apkPath).Length / 1MB)
}

# ---------------- content specs ----------------
$pakV1 = @(
    @{dest = 'Game/Content/Textures/tex_grass.ubulk';       mb = 3.0; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_road.ubulk';        mb = 2.5; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_car.ubulk';         mb = 2.0; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_sky.ubulk';         mb = 1.5; rand = 0.55 },
    @{dest = 'Game/Content/Meshes/car.uasset';              mb = 0.2; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/car.uexp';                mb = 1.5; rand = 0.5 },
    @{dest = 'Game/Content/Meshes/track.uasset';            mb = 0.2; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/track.uexp';              mb = 2.0; rand = 0.5 },
    @{dest = 'Game/Content/Meshes/tree.uasset';             mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/tree.uexp';               mb = 0.6; rand = 0.5 },
    @{dest = 'Game/Content/Audio/music.bnk';                mb = 2.5; rand = 1.0 },
    @{dest = 'Game/Content/Audio/engine.wem';               mb = 1.0; rand = 1.0 },
    @{dest = 'Game/Content/Audio/ambient.wem';              mb = 1.2; rand = 1.0 },
    @{dest = 'Game/Content/Maps/main.umap';                 mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Maps/main.uexp';                 mb = 1.5; rand = 0.6 },
    @{dest = 'Game/Content/Maps/garage.umap';               mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Maps/garage.uexp';               mb = 0.8; rand = 0.6 },
    @{dest = 'Game/Content/Shaders/global.ushaderbytecode'; mb = 3.0; rand = 1.0 }
)
$looseV1 = @(
    @{dest = 'Engine/Content/BasicShapes/readme.txt'; mb = 0.05; rand = 0.0 },
    @{dest = 'Game/AssetRegistry.bin';                mb = 1.0;  rand = 0.1 },
    @{dest = 'Game/Content/Movies/intro.mp4';         mb = 4.0;  rand = 1.0 }
)
$pakV2 = @(
    @{dest = 'Game/Content/Textures/tex_grass.ubulk';       mb = 3.0; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_road.ubulk';        mb = 2.5; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_car.ubulk';         mb = 5.0; rand = 0.55 },
    @{dest = 'Game/Content/Textures/tex_sky.ubulk';         mb = 1.5; rand = 0.55 },
    @{dest = 'Game/Content/Meshes/car.uasset';              mb = 0.2; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/car.uexp';                mb = 1.5; rand = 0.5 },
    @{dest = 'Game/Content/Meshes/track.uasset';            mb = 0.2; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/track.uexp';              mb = 0.8; rand = 0.5 },
    @{dest = 'Game/Content/Meshes/tree.uasset';             mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Meshes/tree.uexp';               mb = 0.6; rand = 0.5 },
    @{dest = 'Game/Content/Audio/music.bnk';                mb = 2.5; rand = 1.0 },
    @{dest = 'Game/Content/Audio/engine.wem';               mb = 1.0; rand = 1.0 },
    @{dest = 'Game/Content/Maps/main.umap';                 mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Maps/main.uexp';                 mb = 1.5; rand = 0.6 },
    @{dest = 'Game/Content/Maps/garage.umap';               mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Maps/garage.uexp';               mb = 0.8; rand = 0.6 },
    @{dest = 'Game/Content/Maps/desert.umap';               mb = 0.1; rand = 0.3 },
    @{dest = 'Game/Content/Maps/desert.uexp';               mb = 2.5; rand = 0.6 },
    @{dest = 'Game/Content/Shaders/global.ushaderbytecode'; mb = 3.0; rand = 1.0 }
)
$looseV2 = @(
    @{dest = 'Engine/Content/BasicShapes/readme.txt'; mb = 0.05; rand = 0.0 },
    @{dest = 'Game/AssetRegistry.bin';                mb = 1.3;  rand = 0.1 },
    @{dest = 'Game/Content/Movies/intro.mp4';         mb = 4.0;  rand = 1.0 },
    @{dest = 'Game/Content/Movies/outro.mp4';         mb = 1.5;  rand = 1.0 }
)

Build-Apk 'v1' $pakV1 $looseV1 (Join-Path $OutDir 'demo_v1.apk')
Build-Apk 'v2' $pakV2 $looseV2 (Join-Path $OutDir 'demo_v2.apk')
