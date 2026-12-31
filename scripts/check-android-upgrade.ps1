# Read-only preflight. Never sign, install or export key material here.
param(
    [string]$SigningDir = "$env:LOCALAPPDATA\ClashLite-Signing",
    [string]$BuildTools = "$env:LOCALAPPDATA\Android\Sdk\build-tools\35.0.0",
    [string]$BaselineApk,
    [string]$CandidateApk,
    [switch]$ApkOnly,
    [switch]$Android9Handoff
)
$ErrorActionPreference = 'Stop'
# ClashLite Android v0.1.2 release certificate, also pinned by the old release workflow.
$expected = 'FBE9E1E7CFF1F091AE1A73A02F5EC15FACDFBD474040C6DDDA58DE7E64502AC1'
if ($ApkOnly) {
    if (!$BaselineApk) { throw 'APK-only verification requires -BaselineApk.' }
} else {
    $password = $null
    $cert = $null
    try {
        $password = ConvertTo-SecureString (Get-Content -LiteralPath "$SigningDir\password.dpapi" -Raw).Trim()
        $cert = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new(
            "$SigningDir\release.p12", $password,
            [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::EphemeralKeySet)
        if (!$cert.HasPrivateKey -or $cert.GetCertHashString('SHA256') -ne $expected) {
            throw 'Unexpected release certificate or missing private key.'
        }
        Write-Output 'Local signing identity matches Android v0.1.2.'
    } finally {
        if ($cert) { $cert.Dispose() }
        if ($password) { $password.Dispose() }
    }
}

function Read-ClashLiteReleaseInfo([string]$Path) {
    $apk = (Resolve-Path -LiteralPath $Path).Path
    $signers = & "$BuildTools\apksigner.bat" verify --verbose --print-certs $apk
    if ($LASTEXITCODE -ne 0) { throw 'Invalid APK signature.' }
    $counts = @($signers | Where-Object { $_ -match '^Number of signers:' })
    # Build Tools 37 changed the prefix of a v3 certificate line.
    $digests = @($signers | Where-Object { $_ -match 'certificate SHA-256 digest:' })
    if ($counts.Count -ne 1 -or $counts[0] -ne 'Number of signers: 1' -or
        $digests.Count -ne 1 -or $digests[0] -notmatch "certificate SHA-256 digest: $expected$") {
        throw 'APK signer differs from Android v0.1.2.'
    }
    $info = & "$BuildTools\aapt.exe" dump badging $apk
    if ($LASTEXITCODE -ne 0 -or $info -contains 'application-debuggable' -or
        $info[0] -cnotmatch "^package: name='app\.clashlite' versionCode='(\d+)'") {
        throw 'Expected a non-debuggable app.clashlite APK.'
    }
    $code = [long]$Matches[1]
    $identity = $info[0] -cmatch " versionName='0\.6\.2'"
    $abis = @($info | Where-Object { $_ -cmatch '^native-code:' })
    $arm64 = $abis.Count -eq 1 -and $abis[0] -cmatch "^native-code:\s*'arm64-v8a'$"
    $sdk = @($info | Where-Object { $_ -cmatch "^sdkVersion:'[0-9]+'$" })
    if ($sdk.Count -ne 1 -or $sdk[0] -cnotmatch "^sdkVersion:'([0-9]+)'$") {
        throw 'APK must declare a numeric minimum Android API level.'
    }
    $api = [int]$Matches[1]
    Write-Output ([PSCustomObject]@{ Code = $code; MinApi = $api; Handoff = $identity -and $arm64 })
}

$minimum = 7 # Android 0.1.4
if ($BaselineApk) {
    $old = Read-ClashLiteReleaseInfo $BaselineApk
    $oldCode = $old.Code
    $minimum = [Math]::Max([long]$minimum, $oldCode)
    Write-Output "Verified Android baseline versionCode=$oldCode minSdk=$($old.MinApi)."
}
if ($CandidateApk) {
    if (!$BaselineApk) { throw 'Provide the latest released APK as -BaselineApk.' }
    $new = Read-ClashLiteReleaseInfo $CandidateApk
    $newCode = $new.Code
    if ($newCode -le $minimum) { throw "Candidate versionCode must exceed $minimum." }
    if ($Android9Handoff) {
        if (!$new.Handoff -or $old.MinApi -ne 26 -or $new.MinApi -ne 28 -or $newCode -ne 8) {
            throw 'Android 9 handoff requires signed ARM64 0.6.2 versionCode 8 and API 26 -> 28.'
        }
        Write-Warning 'Android 8 users may see this update but cannot install it. Keep the previous release available.'
    } elseif ($new.MinApi -gt $old.MinApi) {
        throw "Android API $($old.MinApi) through $($new.MinApi - 1) cannot install this update."
    }
    Write-Output "Upgrade identity verified ($oldCode -> $newCode). Data migration still requires device testing."
}
