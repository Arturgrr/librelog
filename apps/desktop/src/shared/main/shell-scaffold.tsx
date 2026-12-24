import { cn } from "@anlg/utils";

export function MainShellScaffold({
  children,
  edgeToEdge = false,
}: {
  children: React.ReactNode;
  edgeToEdge?: boolean;
}) {
  return (
    <div
      className={cn([
        "bg-background flex h-full overflow-hidden",
        edgeToEdge
          ? [
              "[&_[data-chat-floating-anchor]]:rounded-none",
              "[&_[data-chat-floating-anchor]]:border-0",
            ]
          : "[&_[data-chat-floating-anchor]]:my-2 [&_[data-chat-floating-anchor]]:mr-2",
      ])}
      data-testid="main-app-shell"
    >
      {children}
    </div>
  );
}
