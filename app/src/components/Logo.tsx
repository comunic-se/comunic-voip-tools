// Marca Comunic.se + "voip tools", construída pela proporção áurea (docs/design/SINAL.md):
// maiúsculas = H/φ, "voip tools" = H/φ³, respiros = H/φ⁴, com H = altura dos triângulos.
export function Logo({ height = 34, compact = false }: { height?: number; compact?: boolean }) {
  const vbWidth = compact ? 188 : 582;
  return (
    <svg
      width={(height * vbWidth) / 100}
      height={height * 1.02}
      viewBox={`0 -1 ${vbWidth} 102`}
      role="img"
      aria-label="Comunic.se voip tools"
    >
      <path d="M0 100 L57.735 0 L115.470 100 Z" fill="var(--brand-cyan)" />
      <path d="M72.325 0 L187.795 0 L130.060 100 Z" fill="var(--brand-blue)" />
      {!compact && (
        <>
          <text x="200.001" y="61.803" fill="var(--text)" fontFamily="'Barlow Condensed'" fontWeight={800} fontSize={88.29}>
            COMUNIC.SE
          </text>
          <text x="201.238" y="100" fill="var(--text)" fontFamily="Barlow" fontWeight={300} fontSize={33.724} letterSpacing={26.93}>
            voip tools
          </text>
        </>
      )}
    </svg>
  );
}
