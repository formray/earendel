import { Spinner } from "@/kit";

/** What a section shows while its code loads (Files and Terminal load when first shown). */
export function Loading() {
  return (
    <div className="flex h-full items-center justify-center text-muted">
      <Spinner />
    </div>
  );
}
