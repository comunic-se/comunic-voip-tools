# ============================================================================
#  Cria o repositório comunic-se/comunic-voip-tools (privado) e envia o
#  conteúdo desta pasta. Rode UMA vez, a partir da raiz do repositório:
#     powershell -ExecutionPolicy Bypass -File .\scripts\publicar-no-github.ps1
# ============================================================================
$ErrorActionPreference = "Stop"
$Org  = "comunic-se"
$Repo = "comunic-voip-tools"
$Desc = "Comunic - Voip Tools 3.0: diagnóstico de rede e VoIP para Windows e Linux"

Set-Location (Split-Path $PSScriptRoot -Parent)
Write-Host "Pasta do repositório: $(Get-Location)" -ForegroundColor Cyan

gh auth status | Out-Null

# 0. Move os arquivos de configuração do GitHub e do VS Code para o lugar
$extras = Join-Path $PSScriptRoot "extras"
if (Test-Path $extras) {
    Copy-Item (Join-Path $extras "github") ".github" -Recurse -Force
    Copy-Item (Join-Path $extras "vscode") ".vscode" -Recurse -Force
    Remove-Item $extras -Recurse -Force
    Write-Host "  [ok] .github e .vscode no lugar" -ForegroundColor Green
}

# 1. Git local
if (-not (Test-Path ".git")) {
    git init -b main | Out-Null
    Write-Host "  [ok] repositório Git criado" -ForegroundColor Green
}
git add -A
git diff --cached --quiet
if ($LASTEXITCODE -ne 0) {
    git commit -m "chore: estrutura inicial do Comunic - Voip Tools 3.0" | Out-Null
    Write-Host "  [ok] primeiro commit" -ForegroundColor Green
}

# 2. GitHub
$ErrorActionPreference = "Continue"
gh repo view "$Org/$Repo" 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
    gh repo create "$Org/$Repo" --private --description "$Desc" --source . --remote origin --push
    if ($LASTEXITCODE -ne 0) { Write-Host "  [!] não foi possível criar o repositório (veja a mensagem acima)" -ForegroundColor Yellow; exit 1 }
    Write-Host "  [ok] repositório criado e enviado" -ForegroundColor Green
} else {
    if (-not (git remote | Select-String -Quiet "origin")) { git remote add origin "https://github.com/$Org/$Repo.git" }
    git push -u origin main
    Write-Host "  [ok] enviado para o repositório existente" -ForegroundColor Green
}

# 3. Ajustes do repositório: só squash merge e apagar branch após o merge
gh repo edit "$Org/$Repo" --enable-squash-merge --enable-merge-commit=false --enable-rebase-merge=false --delete-branch-on-merge | Out-Null
Write-Host "  [ok] configurado: squash merge e limpeza de branches" -ForegroundColor Green

Write-Host ""
Write-Host "Pronto: https://github.com/$Org/$Repo" -ForegroundColor Cyan
gh repo view "$Org/$Repo" --web
