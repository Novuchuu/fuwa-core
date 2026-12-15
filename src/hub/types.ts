/** Hub command schema v1 (see docs in consumer apps). */
export type HubOp = 'add' | 'edit' | 'remove' | 'restore' | 'check';
export type HubEntity = 'task' | 'habit' | 'checkin' | 'event' | 'due' | 'line' | 'deck' | 'card';
export type HubApp = 'focus' | 'plan' | 'note' | 'cards';

export type HubCommand = {
  v: 1;
  id: string;
  ts: number;
  from: string;
  app: HubApp;
  op: HubOp;
  entity: HubEntity;
  eid?: string;
  fields?: Record<string, unknown>;
  base?: { mod?: number };
};

export type HubApplyResult = {
  ok: boolean;
  eid?: string;
  err?: string;
  conflict?: boolean;
};

export type HubEntityHandler = {
  add?: (cmd: HubCommand) => HubApplyResult | Promise<HubApplyResult>;
  edit?: (cmd: HubCommand) => HubApplyResult | Promise<HubApplyResult>;
  remove?: (cmd: HubCommand) => HubApplyResult | Promise<HubApplyResult>;
  restore?: (cmd: HubCommand) => HubApplyResult | Promise<HubApplyResult>;
  check?: (cmd: HubCommand) => HubApplyResult | Promise<HubApplyResult>;
};

export type HubHandlerMap = Partial<Record<HubEntity, HubEntityHandler>>;

export type TodayApplied = { id: string; ok: boolean; eid?: string; err?: string };

export type TodayFile = {
  app: HubApp | string;
  updatedAt?: number;
  applied?: TodayApplied[];
  [key: string]: unknown;
};