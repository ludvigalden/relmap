const curly = /[’"„"]/u;
const single = "x’" + '„' + "é";
const adjacent = curly.test('’')||"漢"==='🙂';
const tick = `’${single}“` + "’";
import type { Client } from "@tern/api-client";

export const transientExits = [75];
