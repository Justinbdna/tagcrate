import type { ReactNode } from "react";

interface GlassShellProps {
  children: ReactNode;
}

/**
 * Conteneur principal style Apple HIG :
 * Fond fenêtre solide à fort contraste (#F5F5F7 en clair, #161618 en sombre).
 */
export function GlassShell({ children }: GlassShellProps) {
  return (
    <div className="ambient-canvas relative h-screen w-screen overflow-hidden p-3.5 text-primary select-none">
      <div className="relative z-10 flex h-full w-full gap-3.5">{children}</div>
    </div>
  );
}
