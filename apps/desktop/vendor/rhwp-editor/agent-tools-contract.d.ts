import type { RhwpAgentToolCallOptionsV1, RhwpAgentToolDefV1, RhwpAgentToolResultV1 } from './index.js';

export declare function validateAgentToolCall(
  name: unknown,
  input: unknown,
  options: unknown,
): { name: string; input: unknown; options: RhwpAgentToolCallOptionsV1 };
export declare function validateAgentToolList(value: unknown): RhwpAgentToolDefV1[];
export declare function validateAgentToolResult(value: unknown): RhwpAgentToolResultV1;
