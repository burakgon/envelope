// What each version of Envelope brought: CHANGELOG.md, which GitHub and the server's page `/changelog`
// (crates/envelope-server/src/changelog.rs) show as well. It is written in English.

export interface VersionNotes {
  version: string;
  /** The day it came out, as `2026-12-27`. */
  date: string | null;
  /** Markdown. */
  text: string;
}

const FILES = 'https://github.com/burakgon/envelope/blob/v';

/** The versions that are out, the newest first. What comes next is left out. */
export function versions(changelog: string): VersionNotes[] {
  const notes: VersionNotes[] = [];
  for (const part of changelog.split(/^## \[/m).slice(1)) {
    const [head, version, date] = /^(\d+\.\d+\.\d+)\](?: — (\d{4}-\d\d-\d\d))?.*\n/.exec(part) ?? [];
    if (!head) continue;
    const text = part
      .slice(head.length)
      // Where the numbers of the versions lead, at the end of the file.
      .replace(/^\[[^\]]+\]: \S+$/gm, '')
      // Other files of the project, as they were in that version.
      .replace(/\]\((?![a-z]+:)([^)\s]+)\)/gi, `](${FILES}${version}/$1)`);
    notes.push({ version, date: date ?? null, text: text.trim() });
  }
  return notes;
}
