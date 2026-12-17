/**
 * jsdom 仅用于单测构造 DOM；仓库未引入 `@types/jsdom`（避免改动 package-lock）。
 * 这里给最小模块声明：测试内只用到 `JSDOM` 构造器与 `window.document`。
 */
declare module "jsdom" {
  export interface JSDOMOptions {
    url?: string;
  }

  export class JSDOM {
    constructor(html?: string, options?: JSDOMOptions);
    readonly window: Window & {
      document: Document;
      MouseEvent: typeof MouseEvent;
      KeyboardEvent: typeof KeyboardEvent;
      Event: typeof Event;
    };
  }
}
