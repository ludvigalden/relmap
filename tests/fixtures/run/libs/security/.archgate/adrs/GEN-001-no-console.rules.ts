/// <reference path="../rules.d.ts" />
export default {
  rules: {
    "no-console": {
      description: "Sources do not call console.log",
      check: async (ctx) => {
        for (const file of ctx.scopedFiles.filter((f) => f.startsWith("src/"))) {
          for (const m of await ctx.grep(file, /console\.log/)) {
            ctx.report.violation({ message: "console.log is not allowed", file: m.file, line: m.line });
          }
        }
      },
    },
  },
} satisfies RuleSet;
