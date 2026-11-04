# ============================================================================
#  Coloca no lugar os arquivos de .github e .vscode que chegam em scripts\extras
#  (as ferramentas do Claude não gravam nessas pastas). Rode na raiz do repositório:
#     powershell -ExecutionPolicy Bypass -File .\scripts\aplicar-extras.ps1
# ============================================================================
Set-Location (Split-Path $PSScriptRoot -Parent)
$extras = Join-Path $PSScriptRoot "extras"
if (-not (Test-Path $extras)) { Write-Host "Nada para aplicar." -ForegroundColor Cyan; exit 0 }
foreach ($par in @(@("github", ".github"), @("vscode", ".vscode"))) {
    $origem = Join-Path $extras $par[0]
    if (Test-Path $origem) {
        New-Item -ItemType Directory -Force -Path $par[1] | Out-Null
        Copy-Item (Join-Path $origem "*") $par[1] -Recurse -Force
        Write-Host "  [ok] $($par[1]) atualizado" -ForegroundColor Green
    }
}
Remove-Item $extras -Recurse -Force
Write-Host "Pronto. Confira com: git status" -ForegroundColor Cyan
