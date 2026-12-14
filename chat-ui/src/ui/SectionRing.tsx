/** 0.5's ParticleRing (SidebarControls.swift): eight particles on a 9 px ring, larger and smaller in turn, in the accent. */
export function SectionRing() {
  return (
    <svg aria-hidden data-section-ring width="9" height="9" viewBox="0 0 9 9" className="shrink-0 text-accent">
      {Array.from({ length: 8 }, (_, i) => {
        const a = Math.PI / 2 - (i * 2 * Math.PI) / 8;
        return <circle key={i} cx={4.5 + 3.5 * Math.cos(a)} cy={4.5 - 3.5 * Math.sin(a)} r={i % 2 === 0 ? 0.9 : 0.65} fill="currentColor" />;
      })}
    </svg>
  );
}
