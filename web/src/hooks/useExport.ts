import { useMutation } from "@tanstack/react-query";

import { ApiError, api, heard, type ErrorBody } from "@/api/client";

/** An exported site: the archive, and the name the server gave it. */
export interface Exported {
  archive: Blob;
  name: string;
}

/**
 * useExportSite builds the site as a deployment gets it and fetches it as a
 * zip archive. The build can take a while, so it is a mutation the page can
 * show progress for, and saving it is a separate step.
 */
export function useExportSite() {
  return useMutation({
    mutationFn: async (): Promise<Exported> => {
      const { data, error, response } = await api.POST("/export", { parseAs: "blob" });
      if (error) throw new ApiError(error.error.code, error.error.message, error.error.field);
      return {
        archive: data as unknown as Blob,
        name: attachmentName(response.headers.get("Content-Disposition")) ?? "site.zip",
      };
    },
  });
}

/**
 * useExportBackup downloads a portable Markdown + kite.yaml + assets/themes/plugins
 * backup zip that can be imported directly on another Kite server.
 */
export function useExportBackup() {
  return useMutation({
    mutationFn: async (): Promise<Exported> => {
      const response = await fetch("/api/v1/export?format=backup", {
        method: "POST",
        credentials: "same-origin",
      });
      heard(response.status);
      if (!response.ok) {
        let parsed: ErrorBody | undefined;
        try {
          parsed = (await response.json()) as ErrorBody;
        } catch {
          // non-JSON error
        }
        if (parsed?.error) {
          throw new ApiError(parsed.error.code, parsed.error.message, parsed.error.field);
        }
        throw new ApiError("internal", `HTTP ${response.status}`);
      }
      const archive = await response.blob();
      return {
        archive,
        name: attachmentName(response.headers.get("Content-Disposition")) ?? "kite-backup.zip",
      };
    },
  });
}

/** attachmentName reads the file name out of a Content-Disposition header. */
function attachmentName(header: string | null): string | undefined {
  const match = header?.match(/filename\*?=(?:UTF-8'')?"?([^";]+)"?/i);
  return match ? decodeURIComponent(match[1]) : undefined;
}

/** saveFile hands a file to the browser to save, as a download link would. */
export function saveFile(file: Blob, name: string) {
  const url = URL.createObjectURL(file);
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  // Revoked after the click has been handled, not during it.
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
