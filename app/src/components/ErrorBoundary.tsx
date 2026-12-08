import { Component, type ErrorInfo, type ReactNode } from "react";
import { appLog } from "../lib/log";
import { t } from "../i18n";

/** Uma tela que quebra não derruba o app: mostra o aviso, registra no log e deixa tentar de novo. */
export class ErrorBoundary extends Component<{ name: string; children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    appLog("error", `ui:${this.props.name}`, error.message, `${error.stack ?? ""}\n\nComponentes:${info.componentStack ?? ""}`);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <section className="panel crash" role="alert">
        <h2 className="display-23">{t("Esta tela encontrou um erro")}</h2>
        <p className="muted">
          {t("O erro foi registrado no log do app (clique na versão, no canto de cima, para ver e copiar o relatório). O resto do app continua funcionando — chamadas e o Monitor não param.")}
        </p>
        <pre className="crash__msg mono">{this.state.error.message}</pre>
        <button type="button" className="btn btn--primary" onClick={() => this.setState({ error: null })}>
          {t("Tentar de novo")}
        </button>
      </section>
    );
  }
}
