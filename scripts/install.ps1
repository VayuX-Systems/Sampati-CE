# SPDX-License-Identifier: AGPL-3.0-or-later
# Sampati Community Edition — Windows PowerShell One-Command Installer (Docker + Direct Native)

[CmdletBinding()]
param(
    [ValidateSet("", "docker", "native")]
    [string]$Mode = $(if ($env:SAMPATI_MODE) { $env:SAMPATI_MODE } else { "" }),

    [ValidateSet("", "pull", "build")]
    [string]$Source = $(if ($env:SAMPATI_DOCKER_SOURCE) { $env:SAMPATI_DOCKER_SOURCE } else { "" }),

    [string]$Dir = $(if ($env:SAMPATI_INSTALL_DIR) { $env:SAMPATI_INSTALL_DIR } else { "" }),

    [string]$Version = $(if ($env:SAMPATI_VERSION) { $env:SAMPATI_VERSION } else { "v0.1.3-beta" }),

    [string]$Branch = $(if ($env:SAMPATI_GIT_BRANCH) { $env:SAMPATI_GIT_BRANCH } else { "main" }),

    [switch]$NoStart,

    [switch]$Yes,

    [switch]$Help
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$RepoUrl = if ($env:SAMPATI_REPO_URL) { $env:SAMPATI_REPO_URL } else { "https://github.com/VayuX-Systems/Sampati-CE.git" }
$BranchExplicit = [bool]$env:SAMPATI_GIT_BRANCH -or $PSBoundParameters.ContainsKey("Branch")
$DefaultMktUrl = "https://raw.githubusercontent.com/VayuX-Systems/sampati-plugin-sdk/main/marketplace/registry.json"
$IsNonInteractive = [bool]$Yes -or ($env:SAMPATI_YES -eq "true")
$SkipStart = [bool]$NoStart -or ($env:SAMPATI_NO_START -eq "true")

function Show-Usage {
    @"
Sampati Community Edition Installer (Windows PowerShell)

Usage:
  irm https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/main/scripts/install.ps1 | iex
  .\scripts\install.ps1 [options]

Options:
  -Mode <docker|native>     Installation method (interactive prompt if omitted)
  -Source <pull|build>      Docker image source: pull GHCR or build locally
  -Dir <path>               Installation directory
  -Version <tag>            Release to install (default: v0.1.3-beta, pinned; pass "latest" explicitly for the moving tag). Docker pull uses this image tag, native and Docker build check out this release tag, and re-running updates SAMPATI_VERSION in .env.
  -Branch <name>            Build from this branch instead of the release tag (explicit override)
  -NoStart                  Generate config and build/pull without starting services
  -Yes                      Accept defaults non-interactively (auto-generates secrets)
  -Help                     Show this help message
"@
}

if ($Help) {
    Show-Usage
    exit 0
}

function Write-Info([string]$Msg) { Write-Host "[sampati] $Msg" -ForegroundColor Cyan }
function Write-Ok([string]$Msg)   { Write-Host "[  ok   ] $Msg" -ForegroundColor Green }
function Write-Warn([string]$Msg) { Write-Host "[ warn  ] $Msg" -ForegroundColor Yellow }
function Stop-Fail([string]$Msg)  { Write-Host "[ error ] $Msg" -ForegroundColor Red; throw $Msg }

function Test-Interactive {
    if ($IsNonInteractive) { return $false }
    try { return [Environment]::UserInteractive -and (-not [Console]::IsInputRedirected) }
    catch { return $false }
}

function Read-PromptValue([string]$Label, [string]$DefaultVal) {
    if (-not (Test-Interactive)) { return $DefaultVal }
    $suffix = if ($DefaultVal) { " [$DefaultVal]" } else { "" }
    $reply = Read-Host "$Label$suffix"
    if ([string]::IsNullOrWhiteSpace($reply)) { return $DefaultVal }
    return $reply.Trim()
}

function Read-PromptSecret([string]$Label) {
    if (-not (Test-Interactive)) { return "" }
    $sec = Read-Host $Label -AsSecureString
    $ptr = [System.Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
    try { return [System.Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) }
    finally { [System.Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }
}

function Read-PromptYesNo([string]$Label, [bool]$DefaultYes = $true) {
    if (-not (Test-Interactive)) { return $DefaultYes }
    $hint = if ($DefaultYes) { "[Y/n]" } else { "[y/N]" }
    $reply = (Read-Host "$Label $hint").Trim().ToLowerInvariant()
    if ([string]::IsNullOrEmpty($reply)) { return $DefaultYes }
    return ($reply -eq "y" -or $reply -eq "yes")
}

function New-RandomBase64Secret([int]$NumBytes) {
    $bytes = New-Object byte[] $NumBytes
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) }
    finally { $rng.Dispose() }
    return [Convert]::ToBase64String($bytes)
}

function Find-LocalRepo {
    $cwd = (Get-Location).Path
    if ((Test-Path (Join-Path $cwd "backend\Cargo.toml")) -and (Test-Path (Join-Path $cwd "frontend\package.json"))) {
        return $cwd
    }
    if ($PSScriptRoot) {
        $parent = Split-Path -Parent $PSScriptRoot
        if ($parent -and (Test-Path (Join-Path $parent "backend\Cargo.toml")) -and (Test-Path (Join-Path $parent "frontend\package.json"))) {
            return $parent
        }
    }
    return $null
}

function Read-EnvValue([string]$EnvPath, [string]$Key, [string]$DefaultVal = "") {
    if (Test-Path $EnvPath) {
        foreach ($line in Get-Content -Path $EnvPath) {
            if ($line -match "^$([regex]::Escape($Key))=(.*)$") {
                $val = $Matches[1].Trim()
                if (($val.StartsWith("'") -and $val.EndsWith("'")) -or ($val.StartsWith('"') -and $val.EndsWith('"'))) {
                    if ($val.Length -ge 2) { $val = $val.Substring(1, $val.Length - 2) }
                }
                return $val
            }
        }
    }
    return $DefaultVal
}

function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $lf = $Content -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText($Path, $lf, $utf8NoBom)
}

function Set-EnvValue([string]$EnvPath, [string]$Key, [string]$Value) {
    $lines = if (Test-Path $EnvPath) { @(Get-Content -Path $EnvPath) } else { @() }
    $prefix = "$Key="
    $updated = $false
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if (-not $updated -and $lines[$i].StartsWith($prefix)) {
            $lines[$i] = "$prefix$Value"
            $updated = $true
        }
    }
    if (-not $updated) {
        $lines += "$prefix$Value"
    }
    Write-Utf8NoBom $EnvPath (($lines -join "`n") + "`n")
}

function Ensure-ApiKeyDigestSecret([string]$EnvPath) {
    $current = Read-EnvValue $EnvPath "SAMPATI_API_KEY_DIGEST_SECRET" ""
    if (-not [string]::IsNullOrWhiteSpace($current)) { return }
    $jwtSecret = Read-EnvValue $EnvPath "SAMPATI_JWT_SECRET" ""
    $digestSecret = New-RandomBase64Secret 48
    while ($digestSecret -eq $jwtSecret) {
        $digestSecret = New-RandomBase64Secret 48
    }
    Set-EnvValue $EnvPath "SAMPATI_API_KEY_DIGEST_SECRET" $digestSecret
    Write-Ok "Added missing SAMPATI_API_KEY_DIGEST_SECRET to existing .env (other secrets untouched)"
}

function Get-SourceRef {
    if ($BranchExplicit -or $Version -eq "latest") { return $Branch }
    return $Version
}

$KnownSettings = @("SAMPATI_ENV","SAMPATI_LOG_LEVEL","SAMPATI_BIND_ADDR","SAMPATI_DATABASE_PATH","SAMPATI_STORAGE_DIR","SAMPATI_PLUGINS_DIR","SAMPATI_DEMO_DIR","SAMPATI_DEMO_MODE_ENABLED","SAMPATI_MARKETPLACE_ENABLED","SAMPATI_MARKETPLACE_INDEX_URL","SAMPATI_ENCRYPTION_KEYS","SAMPATI_JWT_SECRET","SAMPATI_API_KEY_DIGEST_SECRET","SAMPATI_JWT_EXPIRE_MINUTES","SAMPATI_BOOTSTRAP_TOKEN","SAMPATI_AUTH_COOKIE_NAME","SAMPATI_AUTH_COOKIE_SECURE","SAMPATI_CORS_ORIGINS","SAMPATI_ENFORCE_CSRF_ORIGIN","SAMPATI_LOGIN_RATE_LIMIT_MAX","SAMPATI_LOGIN_RATE_LIMIT_WINDOW_SECONDS","SAMPATI_MAX_UPLOAD_BYTES","SAMPATI_DEFAULT_ORG_NAME","SAMPATI_DEFAULT_ENTITY_NAME","SAMPATI_DEFAULT_ENTITY_INDUSTRY","SAMPATI_TRUSTED_PROXIES","SAMPATI_PROXY_SECRET","SAMPATI_METRICS_TOKEN","SAMPATI_WEBHOOK_ALLOW_PRIVATE","SAMPATI_WEBHOOK_ALLOW_LOCAL_HTTP","SAMPATI_LOCAL_COLLECTOR_ROOT","SAMPATI_SCHEDULER_ENABLED","SAMPATI_AI_PROVIDER","SAMPATI_AI_MODEL","SAMPATI_AI_BASE_URL","SAMPATI_AI_API_KEY","SAMPATI_AI_TIMEOUT_SECONDS","SAMPATI_INTERNAL_API_URL","SAMPATI_WEB_PORT","SAMPATI_ENABLE_HSTS","NEXT_PUBLIC_API_URL","NEXT_PUBLIC_API_BASE_URL","SAMPATI_VERSION","SAMPATI_IMAGE_CORE","SAMPATI_IMAGE_WEB","SAMPATI_API_PORT","SAMPATI_WEB_LISTEN","SAMPATI_DOMAIN","SAMPATI_USE_CADDY","SAMPATI_MODE","SAMPATI_DOCKER_SOURCE","SAMPATI_INSTALL_DIR","SAMPATI_REPO_URL","SAMPATI_GIT_BRANCH","SAMPATI_RAW_BASE_URL","SAMPATI_OFFLINE","SAMPATI_NO_START","SAMPATI_YES")

function Warn-UnknownSettings([string]$EnvPath) {
    if (-not (Test-Path $EnvPath)) { return }
    $seen = @{}
    foreach ($line in Get-Content -Path $EnvPath) {
        if ($line -match "^((SAMPATI|NEXT_PUBLIC)_[A-Z0-9_]+)=") {
            $key = $Matches[1]
            if (-not $seen.ContainsKey($key)) {
                $seen[$key] = $true
                if ($KnownSettings -notcontains $key) {
                    Write-Warn "Unknown setting $key in $EnvPath will be ignored; check for a typo."
                }
            }
        }
    }
}

function Warn-IgnoredSettings([string]$EnvPath, [string]$SelectedMode) {
    if ((Read-EnvValue $EnvPath "SAMPATI_HOST_PLUGINS_DIR" "") -ne "" -or (Get-Content -Path $EnvPath -ErrorAction SilentlyContinue | Select-String -Quiet "^SAMPATI_HOST_PLUGINS_DIR=")) {
        Write-Warn "SAMPATI_HOST_PLUGINS_DIR is not used by any install mode and will be ignored; remove it from $EnvPath."
    }
    if ($SelectedMode -eq "docker") {
        $fixed = @{
            "SAMPATI_BIND_ADDR" = "0.0.0.0:8000"
            "SAMPATI_DATABASE_PATH" = "/app/data/sampati.db"
            "SAMPATI_STORAGE_DIR" = "/app/data/evidence_blobs"
            "SAMPATI_PLUGINS_DIR" = "/app/plugins"
            "SAMPATI_INTERNAL_API_URL" = "http://core:8000"
        }
        foreach ($key in $fixed.Keys) {
            $current = Read-EnvValue $EnvPath $key ""
            if ($current -and $current -ne $fixed[$key]) {
                Write-Warn "$key=$current is ignored in Docker mode; the container always uses $($fixed[$key]) (host ports are SAMPATI_API_PORT / SAMPATI_WEB_LISTEN)."
            }
        }
        $demoDir = Read-EnvValue $EnvPath "SAMPATI_DEMO_DIR" ""
        if ($demoDir -and -not $demoDir.StartsWith("/app/data/")) {
            Write-Warn "SAMPATI_DEMO_DIR=$demoDir is a path inside the container, not on the host; keep it under /app/data so the demo workspace survives on the data volume."
        }
        if ((Read-EnvValue $EnvPath "SAMPATI_USE_CADDY" "false") -ne "true") {
            $webPort = Read-EnvValue $EnvPath "SAMPATI_WEB_PORT" ""
            $webListen = Read-EnvValue $EnvPath "SAMPATI_WEB_LISTEN" "3000"
            $listenPort = ($webListen -split ":")[-1]
            if ($webPort -and $webPort -ne $listenPort) {
                Write-Warn "SAMPATI_WEB_PORT=$webPort does not set the Docker host port; SAMPATI_WEB_LISTEN=$webListen does. The dashboard will be on port $listenPort."
            }
        }
    }
    if ($SelectedMode -eq "native" -and (Read-EnvValue $EnvPath "SAMPATI_USE_CADDY" "false") -eq "true") {
        Write-Warn "SAMPATI_USE_CADDY=true is ignored in native mode; Caddy only runs in the Docker stack."
    }
}

function Apply-VersionOverride([string]$EnvPath) {
    $current = Read-EnvValue $EnvPath "SAMPATI_VERSION" ""
    if ($current -eq $Version) { return }
    Set-EnvValue $EnvPath "SAMPATI_VERSION" $Version
    if ($current) {
        Write-Ok "Updated SAMPATI_VERSION in existing .env: $current -> $Version (secrets untouched)"
    } else {
        Write-Ok "Recorded SAMPATI_VERSION=$Version in existing .env (secrets untouched)"
    }
}

function Sync-SourceCheckout([string]$SrcDir) {
    $ref = Get-SourceRef
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Stop-Fail "Git for Windows is required to fetch Sampati CE source."
    }
    if (-not (Test-Path (Join-Path $SrcDir ".git"))) {
        Write-Info "Cloning Sampati CE $ref into $SrcDir..."
        & git clone --depth 1 --branch $ref $RepoUrl $SrcDir
        if ($LASTEXITCODE -ne 0) { Stop-Fail "git clone failed." }
    } else {
        $dirty = & git -C $SrcDir status --porcelain
        if ($dirty) {
            Stop-Fail "Source checkout $SrcDir has local changes; commit, stash or remove them, then re-run so the upgrade to $ref does not overwrite your work."
        }
        Write-Info "Updating Sampati CE source in $SrcDir to $ref..."
        & git -C $SrcDir fetch --depth 1 origin $ref
        if ($LASTEXITCODE -ne 0) { Stop-Fail "git fetch failed." }
        & git -C $SrcDir checkout --detach FETCH_HEAD
        if ($LASTEXITCODE -ne 0) { Stop-Fail "git checkout failed." }
    }
    if (-not $BranchExplicit -and $Version -ne "latest") {
        $checkedOut = (& git -C $SrcDir describe --tags --exact-match 2>$null | Select-Object -First 1)
        if ($checkedOut -ne $Version) {
            Stop-Fail "Source checkout is at '$checkedOut', not the announced version $Version; refusing to install a different version than announced."
        }
        Write-Ok "Source checked out at $Version"
    } else {
        Write-Ok "Source checked out at $ref (explicit branch/latest override)"
    }
}

function Warn-LocalCheckout([string]$SrcDir) {
    $described = (& git -C $SrcDir describe --tags --always 2>$null | Select-Object -First 1)
    if (-not $described) { $described = "unknown" }
    $dirty = & git -C $SrcDir status --porcelain 2>$null
    if ($described -ne $Version -or $dirty) {
        $suffix = if ($dirty) { " with local changes" } else { "" }
        Write-Warn "Building your local checkout at $described$suffix, not the announced release $Version. To install $Version, check out that tag first or run the installer outside a clone."
    } else {
        Write-Ok "Local checkout is at $Version"
    }
}

function Write-NextSteps([string]$DashboardUrl, [string]$EnvPath) {
    Write-Host "  Next steps:"
    Write-Host "    1. Open $DashboardUrl and complete first-run setup to create the admin account."
    Write-Host "    2. When setup asks for the bootstrap token, copy SAMPATI_BOOTSTRAP_TOKEN from $EnvPath (keep that file private)."
    Write-Host "    3. After setup, sign in at $DashboardUrl/login with the admin account you created."
    if ((Read-EnvValue $EnvPath "SAMPATI_DEMO_MODE_ENABLED" "true") -eq "false") {
        Write-Host "    4. Demo workspace is disabled (SAMPATI_DEMO_MODE_ENABLED=false in $EnvPath)."
    } else {
        Write-Host "    4. To look around first, choose 'Explore the demo' on the first-run screen (sample data, removable any time)."
    }
}

function Write-DockerLogs([string]$EnvPath, [string]$ComposeFile, [string[]]$ProfileArgs) {
    Write-Host "  Recent container logs:"
    & docker compose --env-file $EnvPath -f $ComposeFile @ProfileArgs logs --tail=100
}

function Write-EnvFile([string]$EnvFile, [string]$InstallRoot, [string]$SelectedMode) {
    if (Test-Path $EnvFile) {
        if (Read-PromptYesNo "Existing configuration found at $EnvFile. Keep existing secrets and settings?" $true) {
            Write-Ok "Preserving existing .env configuration (secrets untouched)"
            Ensure-ApiKeyDigestSecret $EnvFile
            Apply-VersionOverride $EnvFile
            Warn-UnknownSettings $EnvFile
            Warn-IgnoredSettings $EnvFile $SelectedMode
            return
        }
    }

    Write-Host ""
    Write-Info "Configuring environment (.env) - press Enter to accept [defaults]"

    $envDefault = if ($env:SAMPATI_ENV) { $env:SAMPATI_ENV } else { "production" }
    $envMode = (Read-PromptValue "Runtime environment (production/staging/development)" $envDefault).ToLowerInvariant()

    $defaultUrl = if ($env:SAMPATI_DOMAIN) { "https://$($env:SAMPATI_DOMAIN)" } else { "http://localhost:3000" }
    $accessUrl = (Read-PromptValue "Dashboard access URL (e.g. http://localhost:3000 or https://compliance.company.in)" $defaultUrl).TrimEnd("/")

    $scheme = "http"
    $hostPort = $accessUrl
    if ($accessUrl.StartsWith("https://")) {
        $scheme = "https"
        $hostPort = $accessUrl.Substring(8)
    } elseif ($accessUrl.StartsWith("http://")) {
        $hostPort = $accessUrl.Substring(7)
    }
    $hostPort = ($hostPort -split "/")[0]
    $parts = $hostPort -split ":"
    $domain = $parts[0]
    $webPort = if ($parts.Count -gt 1 -and $parts[1]) { $parts[1] } elseif ($scheme -eq "https") { "443" } else { "3000" }
    $cookieSecure = if ($scheme -eq "https" -or $domain -in @("localhost", "127.0.0.1", "::1")) { "true" } else { "false" }

    $useCaddy = "false"
    $webListen = $webPort
    if ($SelectedMode -eq "docker" -and $scheme -eq "https") {
        if (Read-PromptYesNo "Enable automatic Let's Encrypt HTTPS reverse proxy (Caddy on ports 80/443) for ${domain}?" $true) {
            $useCaddy = "true"
            $webPort = "3000"
            $webListen = "127.0.0.1:3000"
        }
    }

    $corsOrigins = Read-PromptValue "Allowed CORS / CSRF Origin(s) (comma-separated)" $accessUrl
    $apiPort = if ($SelectedMode -eq "native") { Read-PromptValue "Internal Rust API bind port (localhost only)" "8000" } else { "8000" }

    $encKeys = ""
    $jwtSecret = ""
    $apiKeyDigestSecret = ""
    $bootstrapToken = ""
    if (Read-PromptYesNo "Auto-generate strong AES-256-GCM encryption key, JWT signing secret, API key digest secret, and bootstrap token?" $true) {
        $encKeys = "v1:" + (New-RandomBase64Secret 32)
        $jwtSecret = New-RandomBase64Secret 48
        $apiKeyDigestSecret = New-RandomBase64Secret 48
        while ($apiKeyDigestSecret -eq $jwtSecret) {
            $apiKeyDigestSecret = New-RandomBase64Secret 48
        }
        $bootstrapToken = New-RandomBase64Secret 24
        Write-Ok "Generated fresh AES-256-GCM key, JWT signing secret, API key digest secret, and bootstrap token"
    } else {
        while ([string]::IsNullOrWhiteSpace($encKeys)) {
            $encKeys = Read-PromptSecret "Enter SAMPATI_ENCRYPTION_KEYS (format: v1:<32-byte-secret>)"
        }
        while ($jwtSecret.Length -lt 32) {
            $jwtSecret = Read-PromptSecret "Enter SAMPATI_JWT_SECRET (minimum 32 characters)"
            if ($jwtSecret.Length -lt 32) { Write-Warn "JWT secret must be at least 32 characters." }
        }
        while ($apiKeyDigestSecret.Length -lt 32 -or $apiKeyDigestSecret -eq $jwtSecret) {
            $apiKeyDigestSecret = Read-PromptSecret "Enter SAMPATI_API_KEY_DIGEST_SECRET (minimum 32 characters, different from JWT secret)"
            if ($apiKeyDigestSecret.Length -lt 32) { Write-Warn "API key digest secret must be at least 32 characters." }
            elseif ($apiKeyDigestSecret -eq $jwtSecret) { Write-Warn "API key digest secret must differ from SAMPATI_JWT_SECRET." }
        }
        while ($bootstrapToken.Length -lt 16) {
            $bootstrapToken = Read-PromptSecret "Enter SAMPATI_BOOTSTRAP_TOKEN (minimum 16 characters)"
            if ($bootstrapToken.Length -lt 16) { Write-Warn "Bootstrap token must be at least 16 characters." }
        }
    }

    # Shared secret between the dashboard proxy and the API, so
    # forwarded client-address headers cannot be spoofed by a client
    # that reaches either service directly.
    $proxySecret = New-RandomBase64Secret 32

    $mktEnabled = "true"
    $mktUrl = $DefaultMktUrl
    if (Read-PromptYesNo "Enable Community Plugin Marketplace discovery in Dashboard?" $true) {
        $mktUrl = Read-PromptValue "Marketplace registry URL" $DefaultMktUrl
    } else {
        $mktEnabled = "false"
    }

    $schedEnabled = if (Read-PromptYesNo "Enable automated 6-hourly background collection scheduler?" $true) { "true" } else { "false" }

    $aiProvider = "none"
    $aiModel = ""
    $aiBaseUrl = ""
    $aiApiKey = ""
    if (Test-Interactive) {
        Write-Host "`nAssistive AI provider (redacts Indian PII deterministically before outbound calls):"
        Write-Host "  1) none      (100% offline deterministic retrieval - default)"
        Write-Host "  2) ollama    (Local Ollama server - zero external data egress)"
        Write-Host "  3) openai    (Bring Your Own Key)"
        Write-Host "  4) anthropic (Bring Your Own Key)"
    }
    $aiChoice = (Read-PromptValue "Select AI provider [1-4]" "1").ToLowerInvariant()
    switch ($aiChoice) {
        { $_ -eq "2" -or $_ -eq "ollama" } {
            $aiProvider = "ollama"
            $aiBaseUrl = Read-PromptValue "Ollama base URL" "http://127.0.0.1:11434"
            $aiModel = Read-PromptValue "Ollama model name" "llama3.1"
        }
        { $_ -eq "3" -or $_ -eq "openai" } {
            $aiProvider = "openai"
            $aiModel = Read-PromptValue "OpenAI model" "gpt-4o-mini"
            $aiApiKey = Read-PromptSecret "OpenAI API key (optional - can also be set later in UI)"
        }
        { $_ -eq "4" -or $_ -eq "anthropic" } {
            $aiProvider = "anthropic"
            $aiModel = Read-PromptValue "Anthropic model" "claude-3-5-sonnet-latest"
            $aiApiKey = Read-PromptSecret "Anthropic API key (optional - can also be set later in UI)"
        }
    }

    if ($SelectedMode -eq "docker") {
        $dbPath = "/app/data/sampati.db"
        $storageDir = "/app/data/evidence_blobs"
        $pluginsDir = "/app/plugins"
        $internalApiUrl = "http://core:8000"
        $bindAddr = "0.0.0.0:8000"
    } else {
        $normRoot = $InstallRoot -replace "\\", "/"
        $dbPath = "$normRoot/data/sampati.db"
        $storageDir = "$normRoot/data/evidence_blobs"
        $pluginsDir = "$normRoot/plugins"
        $internalApiUrl = "http://127.0.0.1:$apiPort"
        $bindAddr = "127.0.0.1:$apiPort"
    }

    $stamp = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    $content = @"
# Generated by Sampati CE Windows installer on $stamp
# Keep this file private and back up SAMPATI_ENCRYPTION_KEYS safely.

SAMPATI_ENV=$envMode
SAMPATI_LOG_LEVEL=info
SAMPATI_BIND_ADDR=$bindAddr

# Persistence
SAMPATI_DATABASE_PATH=$dbPath
SAMPATI_STORAGE_DIR=$storageDir
SAMPATI_PLUGINS_DIR=$pluginsDir

# Web UI & Reverse Proxy
SAMPATI_DOMAIN=$domain
SAMPATI_WEB_PORT=$webPort
SAMPATI_WEB_LISTEN=$webListen
SAMPATI_API_PORT=$apiPort
SAMPATI_USE_CADDY=$useCaddy
SAMPATI_INTERNAL_API_URL=$internalApiUrl
SAMPATI_VERSION=$Version

# Cryptographic Keys (AES-256-GCM + HS256 JWT + API key HMAC)
SAMPATI_ENCRYPTION_KEYS=$encKeys
SAMPATI_JWT_SECRET=$jwtSecret
SAMPATI_API_KEY_DIGEST_SECRET=$apiKeyDigestSecret
SAMPATI_JWT_EXPIRE_MINUTES=480
SAMPATI_BOOTSTRAP_TOKEN=$bootstrapToken

# Security & Browser Hardening
SAMPATI_AUTH_COOKIE_NAME=sampati_session
SAMPATI_AUTH_COOKIE_SECURE=$cookieSecure
SAMPATI_CORS_ORIGINS='$corsOrigins'
SAMPATI_ENFORCE_CSRF_ORIGIN=true
SAMPATI_LOGIN_RATE_LIMIT_MAX=10
SAMPATI_LOGIN_RATE_LIMIT_WINDOW_SECONDS=300
SAMPATI_PROXY_SECRET=$proxySecret
SAMPATI_MAX_UPLOAD_BYTES=10485760

# Plugin Marketplace, Demo & Scheduler
SAMPATI_DEMO_MODE_ENABLED=true
SAMPATI_MARKETPLACE_ENABLED=$mktEnabled
SAMPATI_MARKETPLACE_INDEX_URL='$mktUrl'
SAMPATI_SCHEDULER_ENABLED=$schedEnabled

# Assistive AI (optional)
SAMPATI_AI_PROVIDER=$aiProvider
SAMPATI_AI_MODEL='$aiModel'
SAMPATI_AI_BASE_URL='$aiBaseUrl'
SAMPATI_AI_API_KEY='$aiApiKey'
SAMPATI_AI_TIMEOUT_SECONDS=30
"@
    Write-Utf8NoBom $EnvFile $content
    try {
        $acct = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
        & icacls $EnvFile /inheritance:r /grant:r "${acct}:(R,W)" *> $null
    } catch {
        # Best effort file permission hardening
    }
    Write-Ok "Saved configuration to $EnvFile"
    Warn-UnknownSettings $EnvFile
    Warn-IgnoredSettings $EnvFile $SelectedMode
}

function Assert-DockerCompose {
    if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
        Stop-Fail "Docker Desktop is required for Docker mode (https://docs.docker.com/desktop/install/windows-install/) or use '-Mode native'."
    }
    & docker compose version *> $null
    if ($LASTEXITCODE -ne 0) {
        Stop-Fail "Docker Compose v2 ('docker compose') is required."
    }
}

function Wait-DockerHealth([string]$EnvFile, [string]$ComposeFile, [string[]]$ProfileArgs) {
    Write-Info "Waiting for Docker services to become healthy..."
    foreach ($svc in @("core", "frontend")) {
        $ready = $false
        for ($i = 0; $i -lt 45; $i++) {
            $cid = (& docker compose --env-file $EnvFile -f $ComposeFile @ProfileArgs ps -q $svc 2>$null | Select-Object -First 1)
            if ($cid) {
                $status = (& docker inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}' $cid 2>$null)
                if ($status) {
                    $parts = $status.Trim() -split " ", 2
                    $state = $parts[0]
                    $health = if ($parts.Count -gt 1) { $parts[1] } else { "none" }
                    if ($state -eq "exited" -or $state -eq "dead" -or $health -eq "unhealthy") {
                        Write-DockerLogs $EnvFile $ComposeFile $ProfileArgs
                        Stop-Fail "$svc failed to start cleanly (state=$state, health=$health); the install has not succeeded. Full logs: docker compose --env-file `"$EnvFile`" -f `"$ComposeFile`" logs $svc"
                    }
                    if ($state -eq "running" -and $health -eq "healthy") {
                        $ready = $true
                        break
                    }
                }
            }
            Start-Sleep -Seconds 2
        }
        if (-not $ready) {
            Write-DockerLogs $EnvFile $ComposeFile $ProfileArgs
            Stop-Fail "$svc did not become healthy in time; the install has not succeeded. Full logs: docker compose --env-file `"$EnvFile`" -f `"$ComposeFile`" logs $svc"
        }
    }
}

function Install-DockerMode {
    Assert-DockerCompose
    $localRepo = Find-LocalRepo
    $targetDir = if ($Dir) { $Dir } elseif ($localRepo) { $localRepo } else { Join-Path $env:USERPROFILE ".sampati" }

    $srcMode = $Source
    if (-not $srcMode) {
        if (Test-Interactive) {
            Write-Host "`nDocker image source:"
            Write-Host "  1) Pull prebuilt GHCR images (fast - recommended for production)"
            Write-Host "  2) Build Docker images locally from source"
        }
        $choice = (Read-PromptValue "Select Docker source [1-2]" "1").ToLowerInvariant()
        $srcMode = if ($choice -eq "2" -or $choice -eq "build") { "build" } else { "pull" }
    }

    New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
    $envFile = Join-Path $targetDir ".env"
    Write-EnvFile $envFile $targetDir "docker"

    $useCaddy = Read-EnvValue $envFile "SAMPATI_USE_CADDY" "false"
    $profileArgs = @()
    if ($useCaddy -eq "true") { $profileArgs = @("--profile", "https") }
    $activeCompose = ""

    if ($srcMode -eq "pull") {
        $useLocalCompose = $localRepo -and (Test-Path (Join-Path $localRepo "compose.prod.yml"))
        $composeFile = if ($useLocalCompose) {
            Join-Path $localRepo "compose.prod.yml"
        } else {
            Join-Path $targetDir "compose.prod.yml"
        }
        if ($useLocalCompose) {
            Warn-LocalCheckout $localRepo
        } else {
            $rawBase = if ($env:SAMPATI_RAW_BASE_URL) { $env:SAMPATI_RAW_BASE_URL } else { "https://raw.githubusercontent.com/VayuX-Systems/Sampati-CE/$(Get-SourceRef)" }
            Write-Info "Downloading compose.prod.yml ($Version) into $targetDir..."
            $tmpCompose = "$composeFile.tmp"
            Invoke-WebRequest -UseBasicParsing -Uri "$rawBase/compose.prod.yml" -OutFile $tmpCompose
            Move-Item -Force $tmpCompose $composeFile
        }
        $activeCompose = $composeFile
        if ($SkipStart) {
            Write-Ok "Prepared Docker production configuration in $targetDir (version $Version; not started)"
            Write-Host "  Start it with: docker compose --env-file `"$envFile`" -f `"$composeFile`" up -d"
            Write-NextSteps "http://localhost:$(Read-EnvValue $envFile 'SAMPATI_WEB_PORT' '3000')" $envFile
            return
        }
        Write-Info "Pulling prebuilt GHCR images (version: $Version)..."
        & docker compose --env-file $envFile -f $composeFile @profileArgs pull
        if ($LASTEXITCODE -eq 0) {
            & docker compose --env-file $envFile -f $composeFile @profileArgs up -d
            if ($LASTEXITCODE -ne 0) {
                Write-DockerLogs $envFile $composeFile $profileArgs
                Stop-Fail "docker compose up failed; the install has not succeeded."
            }
        } else {
            Write-Warn "Prebuilt image pull failed (if GHCR packages are private or unpublished, build locally instead)."
            if (Read-PromptYesNo "Fall back to building Docker images locally from source?" $true) {
                $srcMode = "build"
            } else {
                Stop-Fail "Docker image pull failed."
            }
        }
    }

    if ($srcMode -eq "build") {
        $srcDir = $localRepo
        if (-not $srcDir) {
            $srcDir = Join-Path $targetDir "src"
            Sync-SourceCheckout $srcDir
            Copy-Item -Force $envFile (Join-Path $srcDir ".env")
        } else {
            Warn-LocalCheckout $srcDir
        }
        $activeCompose = Join-Path $srcDir "docker-compose.yml"
        if ($SkipStart) {
            Write-Ok "Prepared local Docker build in $srcDir (not started)"
            Write-Host "  Start it with: docker compose --env-file `"$envFile`" -f `"$activeCompose`" up --build -d"
            Write-NextSteps "http://localhost:$(Read-EnvValue $envFile 'SAMPATI_WEB_PORT' '3000')" $envFile
            return
        }
        Write-Info "Building and starting Docker containers..."
        & docker compose --env-file $envFile -f $activeCompose @profileArgs up --build -d
        if ($LASTEXITCODE -ne 0) {
            Write-DockerLogs $envFile $activeCompose $profileArgs
            Stop-Fail "docker compose up --build failed; the install has not succeeded."
        }
    }

    Wait-DockerHealth $envFile $activeCompose $profileArgs

    $domain = Read-EnvValue $envFile "SAMPATI_DOMAIN" "localhost"
    $webPort = Read-EnvValue $envFile "SAMPATI_WEB_PORT" "3000"
    $dashUrl = if ($useCaddy -eq "true" -or $webPort -eq "443") { "https://$domain" } else { "http://${domain}:$webPort" }

    Write-Host ""
    Write-Ok "Sampati CE Docker stack is running and healthy (version $Version)!"
    Write-Host "  Dashboard URL : $dashUrl"
    Write-NextSteps $dashUrl $envFile
    Write-Host "  Config (.env) : $envFile"
    Write-Host "  Manage stack  : docker compose --env-file `"$envFile`" -f `"$activeCompose`" logs -f"
}

function Write-WindowsCtl([string]$InstallRoot) {
    $psCtlPath = Join-Path $InstallRoot "bin\sampati-ctl.ps1"
    $cmdCtlPath = Join-Path $InstallRoot "bin\sampati-ctl.cmd"

    $psContent = @"
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet("start", "stop", "restart", "status", "logs", "backup", "rotate-keys", "foreground")]
    [string]`$Command = "status",
    [Parameter(Position = 1)]
    [string]`$Arg = ""
)

`$ErrorActionPreference = "Stop"
`$AppDir = '$($InstallRoot -replace "'", "''")'
`$EnvFile = Join-Path `$AppDir ".env"
`$RunDir = Join-Path `$AppDir "run"
`$LogDir = Join-Path `$AppDir "logs"
New-Item -ItemType Directory -Force -Path `$RunDir, `$LogDir | Out-Null

function Import-EnvFile {
    if (-not (Test-Path `$EnvFile)) { throw "Missing `$EnvFile" }
    `$map = @{}
    foreach (`$line in Get-Content -Path `$EnvFile) {
        if (-not `$line -or `$line.TrimStart().StartsWith("#")) { continue }
        `$idx = `$line.IndexOf("=")
        if (`$idx -lt 1) { continue }
        `$k = `$line.Substring(0, `$idx).Trim()
        `$v = `$line.Substring(`$idx + 1).Trim()
        if ((`$v.StartsWith("'") -and `$v.EndsWith("'")) -or (`$v.StartsWith('"') -and `$v.EndsWith('"'))) {
            if (`$v.Length -ge 2) { `$v = `$v.Substring(1, `$v.Length - 2) }
        }
        [Environment]::SetEnvironmentVariable(`$k, `$v, "Process")
        `$map[`$k] = `$v
    }
    return `$map
}

function Test-PidRunning([string]`$PidFile) {
    if (-not (Test-Path `$PidFile)) { return `$null }
    `$raw = (Get-Content -Path `$PidFile -ErrorAction SilentlyContinue | Select-Object -First 1)
    if (-not (`$raw -match '^\d+$')) { return `$null }
    return Get-Process -Id ([int]`$raw) -ErrorAction SilentlyContinue
}

function Start-Sampati {
    `$cfg = Import-EnvFile
    `$apiPort = if (`$cfg["SAMPATI_API_PORT"]) { `$cfg["SAMPATI_API_PORT"] } else { "8000" }
    `$webPort = if (`$cfg["SAMPATI_WEB_PORT"]) { `$cfg["SAMPATI_WEB_PORT"] } else { "3000" }
    if (-not `$env:SAMPATI_INTERNAL_API_URL) { [Environment]::SetEnvironmentVariable("SAMPATI_INTERNAL_API_URL", "http://127.0.0.1:`$apiPort", "Process") }

    if (-not (Test-PidRunning (Join-Path `$RunDir "core.pid"))) {
        `$pCore = Start-Process -FilePath (Join-Path `$AppDir "bin\sampati-ce.exe") -ArgumentList "serve" -WorkingDirectory `$AppDir -RedirectStandardOutput (Join-Path `$LogDir "core.log") -RedirectStandardError (Join-Path `$LogDir "core.err.log") -WindowStyle Hidden -PassThru
        Set-Content -Path (Join-Path `$RunDir "core.pid") -Value `$pCore.Id
    }
    `$coreReady = `$false
    for (`$i = 0; `$i -lt 40; `$i++) {
        try { if ((Invoke-WebRequest -UseBasicParsing -Uri "http://127.0.0.1:`$apiPort/healthz" -TimeoutSec 1).StatusCode -eq 200) { `$coreReady = `$true; break } } catch {}
        Start-Sleep -Milliseconds 250
    }
    if (-not `$coreReady) { throw "core API did not become healthy on 127.0.0.1:`$apiPort. Check `$LogDir\core.err.log" }
    if (-not (Test-PidRunning (Join-Path `$RunDir "web.pid"))) {
        [Environment]::SetEnvironmentVariable("PORT", `$webPort, "Process")
        [Environment]::SetEnvironmentVariable("HOSTNAME", "0.0.0.0", "Process")
        `$pWeb = Start-Process -FilePath "node" -ArgumentList (Join-Path `$AppDir "web\server.js") -WorkingDirectory `$AppDir -RedirectStandardOutput (Join-Path `$LogDir "web.log") -RedirectStandardError (Join-Path `$LogDir "web.err.log") -WindowStyle Hidden -PassThru
        Set-Content -Path (Join-Path `$RunDir "web.pid") -Value `$pWeb.Id
    }
    `$webReady = `$false
    for (`$i = 0; `$i -lt 40; `$i++) {
        try { if ((Invoke-WebRequest -UseBasicParsing -Uri "http://127.0.0.1:`$webPort/login" -TimeoutSec 1).StatusCode -eq 200) { `$webReady = `$true; break } } catch {}
        Start-Sleep -Milliseconds 250
    }
    if (-not `$webReady) { throw "web dashboard did not become ready on 127.0.0.1:`$webPort. Check `$LogDir\web.err.log" }
    Write-Host "Sampati CE started (API 127.0.0.1:`$apiPort, Dashboard 0.0.0.0:`$webPort)"
}

function Stop-Sampati {
    foreach (`$svc in @("web", "core")) {
        `$pf = Join-Path `$RunDir "`$svc.pid"
        `$proc = Test-PidRunning `$pf
        if (`$proc) { Stop-Process -Id `$proc.Id -Force -ErrorAction SilentlyContinue }
        Remove-Item -Path `$pf -Force -ErrorAction SilentlyContinue
    }
    Write-Host "Sampati CE stopped"
}

switch (`$Command) {
    "start" { Start-Sampati }
    "stop" { Stop-Sampati }
    "restart" { Stop-Sampati; Start-Sampati }
    "status" {
        foreach (`$svc in @("core", "web")) {
            `$proc = Test-PidRunning (Join-Path `$RunDir "`$svc.pid")
            if (`$proc) { Write-Host "`${svc}: running (pid `$(`$proc.Id))" } else { Write-Host "`${svc}: stopped" }
        }
    }
    "logs" {
        Get-Content -Path (Join-Path `$LogDir "core.log"), (Join-Path `$LogDir "web.log") -Tail 100 -Wait
    }
    "rotate-keys" {
        Import-EnvFile | Out-Null
        & (Join-Path `$AppDir "bin\sampati-ce.exe") rotate-encryption-keys
    }
    "backup" {
        `$cfg = Import-EnvFile
        `$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
        `$outZip = if (`$Arg) { `$Arg } else { Join-Path `$AppDir "sampati-backup-`$stamp.zip" }
        `$stage = Join-Path ([System.IO.Path]::GetTempPath()) "sampati-backup-`$stamp"
        New-Item -ItemType Directory -Force -Path `$stage | Out-Null
        try {
            if (`$cfg["SAMPATI_DATABASE_PATH"] -and (Test-Path `$cfg["SAMPATI_DATABASE_PATH"])) { Copy-Item `$cfg["SAMPATI_DATABASE_PATH"] (Join-Path `$stage "sampati.db") }
            if (`$cfg["SAMPATI_STORAGE_DIR"] -and (Test-Path `$cfg["SAMPATI_STORAGE_DIR"])) { Copy-Item -Recurse `$cfg["SAMPATI_STORAGE_DIR"] (Join-Path `$stage "evidence_blobs") }
            if (`$cfg["SAMPATI_PLUGINS_DIR"] -and (Test-Path `$cfg["SAMPATI_PLUGINS_DIR"])) { Copy-Item -Recurse `$cfg["SAMPATI_PLUGINS_DIR"] (Join-Path `$stage "plugins") }
            Compress-Archive -Path (Join-Path `$stage "*") -DestinationPath `$outZip -Force
            Write-Host "Backup written: `$outZip (back up `$EnvFile separately in a secret manager)"
        } finally {
            Remove-Item -Recurse -Force `$stage -ErrorAction SilentlyContinue
        }
    }
    "foreground" {
        `$cfg = Import-EnvFile
        `$apiPort = if (`$cfg["SAMPATI_API_PORT"]) { `$cfg["SAMPATI_API_PORT"] } else { "8000" }
        `$webPort = if (`$cfg["SAMPATI_WEB_PORT"]) { `$cfg["SAMPATI_WEB_PORT"] } else { "3000" }
        [Environment]::SetEnvironmentVariable("SAMPATI_INTERNAL_API_URL", "http://127.0.0.1:`$apiPort", "Process")
        [Environment]::SetEnvironmentVariable("PORT", `$webPort, "Process")
        [Environment]::SetEnvironmentVariable("HOSTNAME", "0.0.0.0", "Process")
        `$pCore = Start-Process -FilePath (Join-Path `$AppDir "bin\sampati-ce.exe") -ArgumentList "serve" -WorkingDirectory `$AppDir -NoNewWindow -PassThru
        `$pWeb = Start-Process -FilePath "node" -ArgumentList (Join-Path `$AppDir "web\server.js") -WorkingDirectory `$AppDir -NoNewWindow -PassThru
        try { Wait-Process -Id `$pCore.Id, `$pWeb.Id }
        finally {
            Stop-Process -Id `$pWeb.Id, `$pCore.Id -Force -ErrorAction SilentlyContinue
        }
    }
}
"@
    Write-Utf8NoBom $psCtlPath $psContent
    Write-Utf8NoBom $cmdCtlPath "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0sampati-ctl.ps1`" %*`r`n"
    Write-Ok "Installed CLI helper: $cmdCtlPath"
}

function Install-NativeMode {
    $missing = @()
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $missing += "cargo/rustc (https://rustup.rs/ + Visual Studio C++ Build Tools)" }
    if (-not (Get-Command node -ErrorAction SilentlyContinue))  { $missing += "node >= 20 (https://nodejs.org/)" }
    if (-not (Get-Command npm -ErrorAction SilentlyContinue))   { $missing += "npm" }
    if ($missing.Count -gt 0) {
        Write-Warn "Missing build prerequisites for direct native Windows build:"
        foreach ($m in $missing) { Write-Host "  - $m" -ForegroundColor Red }
        Stop-Fail "Install the prerequisites above, or use Docker Desktop mode ('-Mode docker')."
    }

    $nodeVer = (& node -v).TrimStart("v")
    $nodeMajor = [int](($nodeVer -split "\.")[0])
    if ($nodeMajor -lt 20) {
        Stop-Fail "Node.js >= 20 is required (found v$nodeVer). Recommended: Node 22 LTS."
    }

    $localRepo = Find-LocalRepo
    $defaultRoot = if ($Dir) { $Dir } else { Join-Path $env:LOCALAPPDATA "Sampati" }
    $targetDir = if ($Dir) { $Dir } else { Read-PromptValue "Native installation directory" $defaultRoot }

    New-Item -ItemType Directory -Force -Path (Join-Path $targetDir "bin"), (Join-Path $targetDir "data\evidence_blobs"), (Join-Path $targetDir "plugins"), (Join-Path $targetDir "logs"), (Join-Path $targetDir "run") | Out-Null

    $srcDir = $localRepo
    if (-not $srcDir) {
        $srcDir = Join-Path $targetDir "src"
        Sync-SourceCheckout $srcDir
    } else {
        Warn-LocalCheckout $srcDir
    }

    $envFile = Join-Path $targetDir ".env"
    Write-EnvFile $envFile $targetDir "native"

    Write-Info "Building Rust core engine (sampati-ce.exe release binary)..."
    Push-Location (Join-Path $srcDir "backend")
    try {
        & cargo build --release --locked --bin sampati-ce
        if ($LASTEXITCODE -ne 0) { Stop-Fail "cargo build failed (ensure Visual Studio C++ Build Tools / MSVC linker is installed)." }
    } finally { Pop-Location }

    Write-Info "Building Next.js dashboard (production standalone bundle)..."
    Push-Location (Join-Path $srcDir "frontend")
    try {
        $prevApi = $env:NEXT_PUBLIC_API_URL
        $env:NEXT_PUBLIC_API_URL = ""
        & npm ci --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { Stop-Fail "npm ci failed." }
        & npm run build
        if ($LASTEXITCODE -ne 0) { Stop-Fail "npm run build failed." }
        $env:NEXT_PUBLIC_API_URL = $prevApi
    } finally { Pop-Location }

    Write-Info "Installing binaries and runtime assets into $targetDir..."
    Copy-Item -Force (Join-Path $srcDir "backend\target\release\sampati-ce.exe") (Join-Path $targetDir "bin\sampati-ce.exe")
    $evalDest = Join-Path $targetDir "evals"
    if (Test-Path $evalDest) { Remove-Item -Recurse -Force $evalDest }
    Copy-Item -Recurse -Force (Join-Path $srcDir "backend\evals") $evalDest

    $webDest = Join-Path $targetDir "web"
    if (Test-Path $webDest) { Remove-Item -Recurse -Force $webDest }
    New-Item -ItemType Directory -Force -Path (Join-Path $webDest ".next") | Out-Null
    Copy-Item -Recurse -Force (Join-Path $srcDir "frontend\.next\standalone\*") $webDest
    Copy-Item -Recurse -Force (Join-Path $srcDir "frontend\.next\static") (Join-Path $webDest ".next\static")

    Write-WindowsCtl $targetDir

    if (-not $SkipStart) {
        & (Join-Path $targetDir "bin\sampati-ctl.cmd") start
        if ($LASTEXITCODE -ne 0) { Stop-Fail "Native services failed to start cleanly. Check logs in $targetDir\logs." }
    }

    $domain = Read-EnvValue $envFile "SAMPATI_DOMAIN" "localhost"
    $webPort = Read-EnvValue $envFile "SAMPATI_WEB_PORT" "3000"

    Write-Host ""
    if ($SkipStart) {
        Write-Ok "Sampati CE direct native Windows installation complete (version $Version; not started)!"
        Write-Host "  Start it with: $targetDir\bin\sampati-ctl.cmd start"
    } else {
        Write-Ok "Sampati CE direct native Windows installation complete and healthy (version $Version)!"
    }
    Write-Host "  Dashboard URL : http://${domain}:$webPort"
    Write-NextSteps "http://${domain}:$webPort" $envFile
    Write-Host "  Install dir   : $targetDir"
    Write-Host "  Config (.env) : $envFile"
    Write-Host "  Control CLI   : $targetDir\bin\sampati-ctl.cmd {start|stop|restart|status|logs|backup|rotate-keys}"
}

Write-Host ""
Write-Host "============================================" -ForegroundColor Cyan
Write-Host "  Sampati Community Edition - Windows Setup" -ForegroundColor Cyan
Write-Host "============================================" -ForegroundColor Cyan
Write-Host ""
if ([string]::IsNullOrWhiteSpace($Version)) {
    Stop-Fail "Empty -Version/SAMPATI_VERSION refused. Pass a released tag (default: v0.1.3-beta)."
}
Write-Info "Installing Sampati CE version: $Version"

if (-not $Mode) {
    if (Test-Interactive) {
        Write-Host "Choose installation method:"
        Write-Host "  1) Docker Desktop (Recommended - pull GHCR images or build locally)"
        Write-Host "  2) Direct native Windows build & install (Rust + Next.js, no Docker)"
    }
    $choice = (Read-PromptValue "Select install mode [1-2]" "1").ToLowerInvariant()
    $Mode = if ($choice -eq "2" -or $choice -eq "native" -or $choice -eq "direct") { "native" } else { "docker" }
}

switch ($Mode) {
    "docker" { Install-DockerMode }
    "native" { Install-NativeMode }
}
