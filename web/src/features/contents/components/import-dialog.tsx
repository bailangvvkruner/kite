import { useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  CheckCircleIcon,
  FileArrowUpIcon,
  FileTextIcon,
  FileZipIcon,
  WarningCircleIcon,
  XCircleIcon,
  XIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { ApiError, heard, type ErrorBody } from "@/api/client";
import { useI18n, useProblem } from "@/i18n";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Spinner } from "@/components/ui/spinner";

export interface ImportedItem {
  id: string;
  kind: string;
  slug: string;
  title: string;
  status: string;
  locator: string;
  assets: number;
}

export interface ImportSkipped {
  path: string;
  reason: string;
}

export interface ImportResult {
  imported: ImportedItem[];
  skipped: ImportSkipped[];
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function fileKey(file: File): string {
  return `${file.name}:${file.size}:${file.lastModified}`;
}

export interface ImportPanelProps {
  kind: string;
  /** Called after a clean import with zero skipped files (used by dialogs to close). */
  onCleanSuccess?: (result: ImportResult) => void;
  /** Optional footer renderer; if omitted, renders a standalone submit button. */
  renderFooter?: (state: {
    pending: boolean;
    hasFiles: boolean;
    hasResult: boolean;
    submit: () => void;
  }) => React.ReactNode;
}

export function ImportPanel({ kind, onCleanSuccess, renderFooter }: ImportPanelProps) {
  const { t } = useI18n();
  const problem = useProblem();
  const queryClient = useQueryClient();
  const inputRef = useRef<HTMLInputElement | null>(null);

  const [files, setFiles] = useState<File[]>([]);
  const [dragging, setDragging] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);

  function addFiles(list: FileList | File[]) {
    const incoming = Array.from(list);
    if (incoming.length === 0) return;
    setError(null);
    setResult(null);
    setFiles((prev) => {
      const seen = new Set(prev.map(fileKey));
      const next = [...prev];
      for (const f of incoming) {
        const k = fileKey(f);
        if (!seen.has(k)) {
          seen.add(k);
          next.push(f);
        }
      }
      return next;
    });
  }

  function removeFile(target: File) {
    const k = fileKey(target);
    setFiles((prev) => prev.filter((f) => fileKey(f) !== k));
  }

  async function submit() {
    if (files.length === 0 || pending) return;
    setPending(true);
    setError(null);
    setResult(null);

    try {
      const form = new FormData();
      for (const file of files) {
        form.append("file", file, file.name);
      }
      const response = await fetch(`/api/v1/import?kind=${encodeURIComponent(kind)}`, {
        method: "POST",
        credentials: "same-origin",
        body: form,
      });
      heard(response.status);

      if (!response.ok) {
        let parsed: ErrorBody | undefined;
        try {
          parsed = (await response.json()) as ErrorBody;
        } catch {
          // non-JSON error body
        }
        if (parsed?.error) {
          throw new ApiError(parsed.error.code, parsed.error.message, parsed.error.field);
        }
        throw new ApiError("internal", `HTTP ${response.status}`);
      }

      const data = (await response.json()) as ImportResult;

      if (data.imported.length > 0) {
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ["contents"] }),
          queryClient.invalidateQueries({ queryKey: ["site"] }),
          queryClient.invalidateQueries({ queryKey: ["taxonomies"] }),
          queryClient.invalidateQueries({ queryKey: ["terms"] }),
        ]);
      }

      if (data.imported.length > 0 && data.skipped.length === 0) {
        toast.success(t("import.done", { count: data.imported.length }));
        setFiles([]);
        if (inputRef.current) inputRef.current.value = "";
        if (onCleanSuccess) {
          onCleanSuccess(data);
          return;
        }
        setResult(data);
        return;
      }

      if (data.imported.length > 0) {
        toast.success(
          t("import.doneWithSkipped", {
            imported: data.imported.length,
            skipped: data.skipped.length,
          }),
        );
      }
      setFiles([]);
      if (inputRef.current) inputRef.current.value = "";
      setResult(data);
    } catch (err) {
      if (err instanceof ApiError) {
        setError(err);
      } else if (err instanceof TypeError) {
        setError(new ApiError("unreachable", err.message));
      } else {
        setError(new ApiError("internal", err instanceof Error ? err.message : String(err)));
      }
    } finally {
      setPending(false);
    }
  }

  const problemText = error ? problem(error.code, error.message) : null;

  return (
    <div className="flex flex-col gap-3">
      <input
        ref={inputRef}
        type="file"
        multiple
        accept=".md,.markdown,.zip"
        className="hidden"
        onChange={(e) => {
          if (e.target.files) addFiles(e.target.files);
          e.target.value = "";
        }}
      />

      <button
        type="button"
        disabled={pending}
        onClick={() => inputRef.current?.click()}
        onDragOver={(e) => {
          e.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          if (e.dataTransfer.files) addFiles(e.dataTransfer.files);
        }}
        className={`flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed px-4 py-7 text-center transition-colors ${
          dragging
            ? "border-primary bg-primary/5"
            : "border-border hover:border-foreground/30 hover:bg-muted/40"
        }`}
      >
        <FileArrowUpIcon className="size-7 text-muted-foreground" />
        <div className="text-sm font-medium">{t("import.dropzone")}</div>
        <div className="text-xs text-muted-foreground">{t("import.dropzoneHint")}</div>
      </button>

      {files.length > 0 && (
        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between text-xs text-muted-foreground">
            <span>{files.length}</span>
            <button
              type="button"
              className="hover:text-foreground underline-offset-2 hover:underline"
              disabled={pending}
              onClick={() => setFiles([])}
            >
              {t("import.clear")}
            </button>
          </div>
          <ul className="max-h-44 overflow-y-auto rounded-md border divide-y text-sm">
            {files.map((file) => {
              const isZip = file.name.toLowerCase().endsWith(".zip");
              return (
                <li
                  key={fileKey(file)}
                  className="flex items-center justify-between gap-2 px-3 py-1.5"
                >
                  <span className="flex min-w-0 items-center gap-2">
                    {isZip ? (
                      <FileZipIcon className="size-4 shrink-0 text-muted-foreground" />
                    ) : (
                      <FileTextIcon className="size-4 shrink-0 text-muted-foreground" />
                    )}
                    <span className="truncate">{file.name}</span>
                    <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                      {formatBytes(file.size)}
                    </span>
                  </span>
                  <button
                    type="button"
                    disabled={pending}
                    aria-label={t("import.removeFile", { name: file.name })}
                    onClick={() => removeFile(file)}
                    className="rounded p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground"
                  >
                    <XIcon className="size-3.5" />
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {problemText && (
        <Alert variant="destructive">
          <XCircleIcon />
          <AlertTitle>{problemText.title}</AlertTitle>
          {problemText.detail && <AlertDescription>{problemText.detail}</AlertDescription>}
        </Alert>
      )}

      {result && (
        <div className="flex flex-col gap-2">
          {result.imported.length > 0 ? (
            <Alert>
              <CheckCircleIcon />
              <AlertTitle>{t("import.importedTitle", { count: result.imported.length })}</AlertTitle>
              <AlertDescription>
                <ul className="max-h-28 list-inside list-disc overflow-y-auto">
                  {result.imported.map((item) => (
                    <li key={item.id} className="truncate">
                      {item.title}
                    </li>
                  ))}
                </ul>
              </AlertDescription>
            </Alert>
          ) : (
            <Alert variant="destructive">
              <WarningCircleIcon />
              <AlertTitle>{t("import.noneImported")}</AlertTitle>
            </Alert>
          )}

          {result.skipped.length > 0 && (
            <Alert variant="destructive">
              <WarningCircleIcon />
              <AlertTitle>{t("import.skippedTitle", { count: result.skipped.length })}</AlertTitle>
              <AlertDescription>
                <ul className="max-h-32 list-inside list-disc overflow-y-auto">
                  {result.skipped.map((skip, i) => (
                    <li key={`${skip.path}-${i}`} className="break-all">
                      {skip.path}: {skip.reason}
                    </li>
                  ))}
                </ul>
              </AlertDescription>
            </Alert>
          )}
        </div>
      )}

      {renderFooter ? (
        renderFooter({
          pending,
          hasFiles: files.length > 0,
          hasResult: result !== null,
          submit: () => void submit(),
        })
      ) : (
        <div>
          <Button disabled={files.length === 0 || pending} onClick={() => void submit()}>
            {pending ? <Spinner /> : <FileArrowUpIcon />}
            {pending ? t("import.importing") : t("import.submit")}
          </Button>
        </div>
      )}
    </div>
  );
}

interface DialogProps {
  kind: string;
  kindMany: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function ImportDialog({ kind, kindMany, open, onOpenChange }: DialogProps) {
  const { t } = useI18n();
  const [sessionKey, setSessionKey] = useState(0);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setSessionKey((k) => k + 1);
        onOpenChange(next);
      }}
    >
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{t("import.title", { kind: kindMany })}</DialogTitle>
          <DialogDescription>{t("import.description")}</DialogDescription>
        </DialogHeader>

        <ImportPanel
          key={sessionKey}
          kind={kind}
          onCleanSuccess={() => {
            setSessionKey((k) => k + 1);
            onOpenChange(false);
          }}
          renderFooter={({ pending, hasFiles, hasResult, submit }) => (
            <DialogFooter>
              <DialogClose asChild>
                <Button variant="outline" disabled={pending}>
                  {hasResult && !hasFiles ? t("import.close") : t("common.cancel")}
                </Button>
              </DialogClose>
              <Button disabled={!hasFiles || pending} onClick={submit}>
                {pending ? <Spinner /> : <FileArrowUpIcon />}
                {pending ? t("import.importing") : t("import.submit")}
              </Button>
            </DialogFooter>
          )}
        />
      </DialogContent>
    </Dialog>
  );
}
