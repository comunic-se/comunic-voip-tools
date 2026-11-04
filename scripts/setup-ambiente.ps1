# ============================================================================
#  Comunic - Voip Tools 3.0  -  Configuração do ambiente de desenvolvimento
#  Windows 10/11 x64
#
#  Como rodar (PowerShell como ADMINISTRADOR, nesta pasta):
#     powershell -ExecutionPolicy Bypass -File .\setup-ambiente.ps1
#
#  Pode rodar de novo quantas vezes quiser: o que já estiver instalado é pulado.
# ============================================================================
$ErrorActionPreference = "Continue"
$Host.UI.RawUI.WindowTitle = "Comunic - Voip Tools - configurando ambiente"

function Titulo($t) { Write-Host ""; Write-Host "=== $t ===" -ForegroundColor Cyan }
function Ok($t)     { Write-Host "  [ok] $t" -ForegroundColor Green }
function Aviso($t)  { Write-Host "  [!]  $t" -ForegroundColor Yellow }

function Atualiza-Path {
    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" +
                [Environment]::GetEnvironmentVariable("Path", "User") + ";" +
                "$env:USERPROFILE\.cargo\bin"
}

function Tem($cmd) { [bool](Get-Command $cmd -ErrorAction SilentlyContinue) }

function Instala($id, $nome, $extra = @()) {
    $lista = winget list --id $id -e --accept-source-agreements 2>$null | Out-String
    if ($lista -match [regex]::Escape($id)) { Ok "$nome já instalado"; return }
    Write-Host "  instalando $nome..."
    winget install --id $id -e --silent --accept-package-agreements --accept-source-agreements @extra
    if ($LASTEXITCODE -eq 0) { Ok "$nome instalado" } else { Aviso "${nome}: o winget retornou $LASTEXITCODE (veja acima)" }
}

# ---------------------------------------------------------------------------
Titulo "0. Verificações"
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
          [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Aviso "Não está como administrador. O Windows vai pedir permissão em alguns itens." }
if (-not (Tem "winget")) {
    Aviso "winget não encontrado. Instale o 'Instalador de Aplicativo' pela Microsoft Store e rode de novo."
    exit 1
}
Ok "winget disponível"

# ---------------------------------------------------------------------------
Titulo "1. Programas"
Instala "Git.Git"                      "Git"
Instala "GitHub.cli"                   "GitHub CLI (gh)"
Instala "Microsoft.VisualStudioCode"   "Visual Studio Code" @("--override", "/VERYSILENT /MERGETASKS=!runcode,addcontextmenufiles,addcontextmenufolders,addtopath")
Instala "OpenJS.NodeJS.LTS"            "Node.js LTS"
Instala "Rustlang.Rustup"              "Rust (rustup)"
Instala "Microsoft.EdgeWebView2Runtime" "WebView2 (motor da interface Tauri)"
Instala "Microsoft.VisualStudio.2022.BuildTools" "Compilador C++ da Microsoft (Build Tools 2022)" @(
    "--override", "--wait --quiet --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended")
if (Tem "python") { Ok "Python já instalado ($(python --version 2>&1))" } else { Instala "Python.Python.3.13" "Python 3.13" }
Atualiza-Path

# ---------------------------------------------------------------------------
Titulo "2. Rust e Node"
if (Tem "rustup") {
    rustup default stable-x86_64-pc-windows-msvc | Out-Null
    rustup component add clippy rustfmt 2>$null | Out-Null
    Ok "Rust estável (MSVC) + clippy + rustfmt"
} else { Aviso "rustup ainda não está no PATH. Feche e abra o PowerShell e rode o script de novo." }

if (Tem "corepack") {
    corepack enable 2>$null
    corepack prepare pnpm@latest --activate 2>$null | Out-Null
    Ok "pnpm ativado"
} else { Aviso "Node ainda não está no PATH. Feche e abra o PowerShell e rode o script de novo." }

# ---------------------------------------------------------------------------
Titulo "3. Git"
if (Tem "git") {
    $nomeAtual  = git config --global user.name
    $emailAtual = git config --global user.email
    $nome  = Read-Host "Seu nome para os commits [$nomeAtual]"
    $email = Read-Host "Seu e-mail do GitHub [$emailAtual]"
    if ($nome)  { git config --global user.name  "$nome" }
    if ($email) { git config --global user.email "$email" }
    git config --global init.defaultBranch main
    git config --global core.autocrlf false      # o .gitattributes do repositório cuida das quebras de linha
    git config --global core.longpaths true      # caminhos longos do node_modules / target
    git config --global pull.rebase false
    git config --global fetch.prune true
    git config --global core.editor "code --wait"
    Ok "Git configurado para $(git config --global user.name) <$(git config --global user.email)>"
} else { Aviso "git ainda não está no PATH. Feche e abra o PowerShell e rode o script de novo." }

# ---------------------------------------------------------------------------
Titulo "4. GitHub"
if (Tem "gh") {
    gh auth status 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Write-Host "  Vai abrir o navegador para entrar no GitHub. Escolha: GitHub.com > HTTPS > Login with a web browser."
        gh auth login --hostname github.com --git-protocol https --web
    }
    gh auth setup-git 2>$null
    gh auth status
} else { Aviso "gh ainda não está no PATH. Feche e abra o PowerShell e rode o script de novo." }

# ---------------------------------------------------------------------------
Titulo "5. Extensões do VS Code"
$ext = @(
    "rust-lang.rust-analyzer",        # Rust
    "vadimcn.vscode-lldb",            # depurar Rust
    "tamasfe.even-better-toml",       # Cargo.toml
    "tauri-apps.tauri-vscode",        # Tauri
    "dbaeumer.vscode-eslint",         # TypeScript/React
    "esbenp.prettier-vscode",         # formatação
    "bradlc.vscode-tailwindcss",      # Tailwind
    "ms-python.python",               # Python (integrações)
    "charliermarsh.ruff",             # lint Python
    "eamodio.gitlens",                # histórico do Git
    "github.vscode-pull-request-github",
    "github.vscode-github-actions",
    "editorconfig.editorconfig",
    "usernamehw.errorlens",
    "ms-ceintl.vscode-language-pack-pt-br"
)
if (Tem "code") {
    $ja = code --list-extensions
    foreach ($e in $ext) {
        if ($ja -contains $e) { Ok $e } else { code --install-extension $e --force | Out-Null; Ok "$e instalada" }
    }
} else { Aviso "comando 'code' ainda não está no PATH. Feche e abra o PowerShell e rode o script de novo." }

# ---------------------------------------------------------------------------
Titulo "Resumo"
Atualiza-Path
$itens = [ordered]@{
    "git"    = { git --version }
    "gh"     = { (gh --version)[0] }
    "code"   = { "VS Code " + (code --version)[0] }
    "node"   = { "Node " + (node --version) }
    "pnpm"   = { "pnpm " + (pnpm --version) }
    "rustc"  = { rustc --version }
    "cargo"  = { cargo --version }
    "python" = { python --version 2>&1 }
}
foreach ($k in $itens.Keys) {
    if (Tem $k) { Ok (& $itens[$k]) } else { Aviso "$k não encontrado" }
}
Write-Host ""
Write-Host "Pronto. Se algum item ficou com [!], feche este PowerShell, abra outro e rode o script de novo." -ForegroundColor Cyan
Write-Host "O Npcap (captura de pacotes) será instalado mais tarde, na Fase 1." -ForegroundColor Cyan
