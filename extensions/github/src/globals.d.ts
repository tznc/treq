declare module "*.svg" {
  const markup: string;
  export default markup;
}

/** The extension APIs used here. */
declare const chrome: {
  storage: {
    sync: unknown;
    local: {
      get(key: string): Promise<Record<string, unknown>>;
      set(items: Record<string, unknown>): Promise<void>;
      remove(key: string): Promise<void>;
    };
    onChanged: {
      addListener(listener: (changes: object, area: string) => void): void;
    };
  };
};
