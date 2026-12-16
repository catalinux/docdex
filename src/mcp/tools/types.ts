import type { RepoContext } from '../context/assembly.js';

export interface ToolArguments {
  repo?: string;
  [key: string]: unknown;
}

export interface ToolContext {
  repo?: RepoContext;
  [key: string]: unknown;
}

export interface ToolResult {
  isError?: boolean;
  content: Array<{ type: 'text'; text: string }>;
}

export type ToolHandler = (args: ToolArguments, context: ToolContext) => Promise<ToolResult>;
