import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { expect, test, vi } from "vitest";

vi.mock("~/db", () => ({ useLiveQuery: vi.fn() }));
vi.mock("./folders", () => ({ useFolderPaths: vi.fn() }));

import { SESSION_PEOPLE_SQL } from "./people-and-folders";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

test("lists each note's participants by name and email, without excluded ones", () => {
  const db = new DatabaseSync(":memory:");
  db.exec(
    readFileSync(
      resolve(
        process.cwd(),
        "../../crates/db-app/migrations/20260710223922_canonical_data_model.sql",
      ),
      "utf8",
    ),
  );
  db.exec(`
    INSERT INTO humans (id, name, email) VALUES ('h1', 'Ana Souza', 'ana@acme.com');
    INSERT INTO session_participants (id, session_id, human_id, source)
      VALUES ('p1', 's1', 'h1', 'auto');
    INSERT INTO session_participants (id, session_id, display_name, email, source)
      VALUES ('p2', 's1', 'Bruno', 'bruno@x.com', 'manual'),
             ('p3', 's1', 'Hidden', 'hidden@x.com', 'excluded');
  `);
  expect(db.prepare(SESSION_PEOPLE_SQL).all()).toEqual([
    { session_id: "s1", people: "ana souza ana@acme.com bruno bruno@x.com" },
  ]);
});
