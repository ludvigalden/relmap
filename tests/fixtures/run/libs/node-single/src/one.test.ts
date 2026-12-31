import { expect, test } from "vitest"
import { one } from "./one.ts"
test("one", () => expect(one).toBe(1))
