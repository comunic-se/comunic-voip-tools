export function EmBreve({ titulo, fase, itens }: { titulo: string; fase: string; itens: string[] }) {
  return (
    <div className="page">
      <section className="panel">
        <h1 className="display-37">{titulo}</h1>
        <p className="muted">Chega na {fase}:</p>
        <ul className="list">
          {itens.map((i) => (
            <li key={i}>{i}</li>
          ))}
        </ul>
      </section>
    </div>
  );
}
