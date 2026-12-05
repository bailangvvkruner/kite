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
import { FilterChips } from "@/components/filter-chips";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { Spinner } from "@/components/ui/spinner";

export type ConflictMode = "skip" | "overwrite" | "rename";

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

export interface ImportRestored {
  config: boolean;
  static_files: number;
  theme_files: number;
  plugin_files: number;
}

export interface ImportResult {
  imported: ImportedItem[];
  updated: ImportedItem[];
  skipped: ImportSkipped[];
  restored: ImportRestored;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function fileKey(file: File): string {
  return `${file.name}:${file.size}:${file.lastModified}`;
}

function isArchiveFile(name: string): boolean {
  const lower = name.toLowerCase();
  return (
    lower.endsWith(".zip") ||
    lower.endsWith(".tar") ||
    lower.endsWith(".tar.gz") ||
    lower.endsWith(".tgz")
  );
}

export interface ImportPanelProps {
  kind: string;
  /** Whether to show the "restore site config/themes/plugins" checkbox (default true). */
  showRestoreOption?: boolean;
  /** Default value of restore_config (default true). */
  defaultRestoreConfig?: boolean;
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

export function ImportPanel({
  kind,
  showRestoreOption = true,
  defaultRestoreConfig = true,
  onCleanSuccess,
  renderFooter,
}: ImportPanelProps) {
  const { t } = useI18n();
  const problem = useProblem();
  const queryClient = useQueryClient();
  const inputRef = useRef<HTMLInputElement | null>(null);

  const [files, setFiles] = useState<File[]>([]);
  const [dragging, setDragging] = useState(false);
  const [restoreConfig, setRestoreConfig] = useState(defaultRestoreConfig);
  const [conflict, setConflict] = useState<ConflictMode>("skip");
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
      const params = new URLSearchParams({
        kind,
        restore_config: String(restoreConfig),
        conflict,
      });
      const response = await fetch(`/api/v1/import?${params.toString()}`, {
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

      const raw = (await response.json()) as Partial<ImportResult>;
      const data: ImportResult = {
        imported: raw.imported ?? [],
        updated: raw.updated ?? [],
        skipped: raw.skipped ?? [],
        restored: raw.restored ?? {
          config: false,
          static_files: 0,
          theme_files: 0,
          plugin_files: 0,
        },
      };

      const restoredAny =
        data.restored.config ||
        data.restored.static_files > 0 ||
        data.restored.theme_files > 0 ||
        data.restored.plugin_files > 0;
      const wroteItems = data.imported.length + data.updated.length;

      if (wroteItems > 0 || restoredAny) {
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ["contents"] }),
          queryClient.invalidateQueries({ queryKey: ["site"] }),
          queryClient.invalidateQueries({ queryKey: ["settings"] }),
          queryClient.invalidateQueries({ queryKey: ["themes"] }),
          queryClient.invalidateQueries({ queryKey: ["plugins"] }),
          queryClient.invalidateQueries({ queryKey: ["content-types"] }),
          queryClient.invalidateQueries({ queryKey: ["taxonomies"] }),
          queryClient.invalidateQueries({ queryKey: ["terms"] }),
        ]);
      }

      if ((wroteItems > 0 || restoredAny) && data.skipped.length === 0) {
        if (data.updated.length > 0) {
          toast.success(
            t("import.doneUpdated", {
              imported: data.imported.length,
              updated: data.updated.length,
            }),
          );
        } else if (data.imported.length > 0) {
          toast.success(t("import.done", { count: data.imported.length }));
        } else {
          toast.success(t("import.doneConfigOnly"));
        }
        setFiles([]);
        if (inputRef.current) inputRef.current.value = "";
        if (onCleanSuccess) {
          onCleanSuccess(data);
          return;
        }
        setResult(data);
        return;
      }

      if (wroteItems > 0 || restoredAny) {
        toast.success(
          t("import.doneWithSkipped", {
            imported: data.imported.length,
            updated: data.updated.length,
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
  const restoredSummary = result
    ? [
        result.restored.config ? t("import.restoredConfig") : null,
        result.restored.static_files > 0
          ? t("import.restoredStatic", { count: result.restored.static_files })
          : null,
        result.restored.theme_files > 0
          ? t("import.restoredThemes", { count: result.restored.theme_files })
          : null,
        result.restored.plugin_files > 0
          ? t("import.restoredPlugins", { count: result.restored.plugin_files })
          : null,
      ].filter((v): v is string => v !== null)
    : [];

  return (
    <div className="flex flex-col gap-3">
      <input
        ref={inputRef}
        type="file"
        multiple
        accept=".md,.markdown,.zip,.tar,.gz,.tgz"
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
            {files.map((file) => (
              <li
                key={fileKey(file)}
                className="flex items-center justify-between gap-2 px-3 py-1.5"
              >
                <span className="flex min-w-0 items-center gap-2">
                  {isArchiveFile(file.name) ? (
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
            ))}
          </ul>
        </div>
      )}

      <div className="flex flex-col gap-3 rounded-md border bg-muted/20 p-3 text-sm">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-xs text-muted-foreground">{t("import.conflictLabel")}</span>
          <FilterChips
            label={t("import.conflictLabel")}
            value={conflict}
            onChange={setConflict}
            options={[
              { value: "skip", label: t("import.conflictSkip") },
              { value: "overwrite", label: t("import.conflictOverwrite") },
              { value: "rename", label: t("import.conflictRename") },
            ]}
          />
        </div>

        {showRestoreOption && (
          <div className="flex items-start gap-2">
            <Checkbox
              id="import-restore-config"
              checked={restoreConfig}
              disabled={pending}
              onCheckedChange={(checked) => setRestoreConfig(checked === true)}
            />
            <div className="grid gap-0.5 leading-snug">
              <Label htmlFor="import-restore-config" className="font-normal">
                {t("import.restoreConfig")}
              </Label>
              <p className="text-xs text-muted-foreground">{t("import.restoreConfigHint")}</p>
            </div>
          </div>
        )}
      </div>

      {problemText && (
        <Alert variant="destructive">
          <XCircleIcon />
          <AlertTitle>{problemText.title}</AlertTitle>
          {problemText.detail && <AlertDescription>{problemText.detail}</AlertDescription>}
        </Alert>
      )}

      {result && (
        <div className="flex flex-col gap-2">
          {restoredSummary.length > 0 && (
            <Alert>
              <CheckCircleIcon />
              <AlertTitle>{t("import.restoredTitle")}</AlertTitle>
              <AlertDescription>{restoredSummary.join(" · ")}</AlertDescription>
            </Alert>
          )}

          {result.imported.length > 0 && (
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
          )}

          {result.updated.length > 0 && (
            <Alert>
              <CheckCircleIcon />
              <AlertTitle>{t("import.updatedTitle", { count: result.updated.length })}</AlertTitle>
              <AlertDescription>
                <ul className="max-h-28 list-inside list-disc overflow-y-auto">
                  {result.updated.map((item) => (
                    <li key={item.id} className="truncate">
                      {item.title}
                    </li>
                  ))}
                </ul>
              </AlertDescription>
            </Alert>
          )}

          {result.imported.length === 0 &&
            result.updated.length === 0 &&
            restoredSummary.length === 0 && (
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
          showRestoreOption={false}
          defaultRestoreConfig={false}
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
