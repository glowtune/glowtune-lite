# Builds the Microsoft Store package (MSIX) for Glowtune Lite.
#
#   ./scripts/package-msix.ps1 -IdentityName <Package/Identity/Name> `
#       -Publisher "<Package/Identity/Publisher, CN=...>" `
#       -PublisherDisplayName "<Package/Properties/PublisherDisplayName>"
#
# The three values come from Partner Center, on Glowtune Lite's own "Product
# identity" page. The package is unsigned on purpose: the Store signs it after
# certification. Output: target/msix/Glowtune-Lite_<version>_x64.msix
#
# Add -SkipBuild to reuse target/release/glowtune-lite.exe.
param(
    [Parameter(Mandatory)] [string] $IdentityName,
    [Parameter(Mandatory)] [string] $Publisher,
    [Parameter(Mandatory)] [string] $PublisherDisplayName,
    [string] $DisplayName = "Glowtune Lite: Glow & Lyrics",
    [string] $OutName,
    [switch] $SkipBuild
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent

# Store versions have four parts and the last one must be 0: 0.1.0 -> 0.1.0.0.
$conf = Get-Content "$root/lite/tauri.conf.json" -Raw | ConvertFrom-Json
$version = "$($conf.version).0"

$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object FullName | Select-Object -Last 1
if (-not $sdk) { throw "makeappx.exe not found: install the Windows 10/11 SDK." }

$exe = "$root/target/release/glowtune-lite.exe"
if (-not $SkipBuild) {
    # A plain cargo build, never `cargo tauri build`: that stamps the marker of
    # an installed copy into the exe. The remaps keep this PC's folder names
    # out of it.
    $env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=u"
    $env:CFLAGS = "/d1trimfile:$env:USERPROFILE"
    $env:CXXFLAGS = $env:CFLAGS
    Push-Location $root
    $ErrorActionPreference = "Continue"
    try { & cmd /c "cargo build --locked --release -p glowtune-lite 2>&1"; if ($LASTEXITCODE) { throw "build failed" } }
    finally { Pop-Location; $ErrorActionPreference = "Stop" }
}
if (-not (Test-Path $exe)) { throw "$exe is missing; run without -SkipBuild." }
$bytes = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($exe))
if ($bytes.IndexOf($env:USERPROFILE, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
    throw "The exe holds this PC's user folder path; rebuild without -SkipBuild."
}

# Stage the package contents.
$stage = "$root/target/msix/stage"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force "$stage/Assets" | Out-Null
Copy-Item $exe "$stage/glowtune-lite.exe"
Copy-Item "$root/LICENSE" "$stage/LICENSE.txt"
Copy-Item "$root/THIRD-PARTY-NOTICES.md" "$stage/THIRD-PARTY-NOTICES.txt"
Copy-Item "$root/lite/icons/store/*.png" "$stage/Assets/"

$esc = { param($s) [System.Security.SecurityElement]::Escape($s) }
$about = "Synced lyrics, an edge glow and a music wallpaper for whatever you play."
$manifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:desktop="http://schemas.microsoft.com/appx/manifest/desktop/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap desktop rescap">
  <Identity Name="$(& $esc $IdentityName)" Publisher="$(& $esc $Publisher)" Version="$version" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>$(& $esc $DisplayName)</DisplayName>
    <PublisherDisplayName>$(& $esc $PublisherDisplayName)</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
    <Description>$about</Description>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Resources>
    <Resource Language="en-us" />
  </Resources>
  <Applications>
    <Application Id="GlowtuneLite" Executable="glowtune-lite.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements
        DisplayName="Glowtune Lite"
        Description="$about"
        BackgroundColor="transparent"
        Square150x150Logo="Assets\Square150x150Logo.png"
        Square44x44Logo="Assets\Square44x44Logo.png">
      </uap:VisualElements>
      <Extensions>
        <!-- "Start with Windows": off until the user turns it on. -->
        <desktop:Extension Category="windows.startupTask" Executable="glowtune-lite.exe" EntryPoint="Windows.FullTrustApplication">
          <desktop:StartupTask TaskId="GlowtuneLiteStartup" Enabled="false" DisplayName="Glowtune Lite" />
        </desktop:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities>
    <Capability Name="internetClient" />
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
[System.IO.File]::WriteAllText("$stage/AppxManifest.xml", $manifest, (New-Object System.Text.UTF8Encoding $false))

if (-not $OutName) { $OutName = "Glowtune-Lite_${version}_x64.msix" }
$out = "$root/target/msix/$OutName"
if (Test-Path $out) { Remove-Item $out }
& $sdk.FullName pack /o /d $stage /p $out
if ($LASTEXITCODE) { throw "makeappx failed" }
Write-Host "`nStore package: $out"
