/** One board. Its key in SPACES names it in URLs and in every row it owns. */
export interface SpaceConfig {
  label: string;
  /** The Tracon interface "Start in Tracon" opens for this space's tasks. */
  tracon?: string;
  /** The Access service tokens that may use this space: client id to the name recorded as the author. */
  agents: Record<string, string>;
}

declare global {
  namespace Cloudflare {
    interface Env {
      DB: D1Database;
      /** The built page. Read only past the Access check. */
      ASSETS: Fetcher;
      HOST: string;
      /** <team>.cloudflareaccess.com */
      ACCESS_TEAM_DOMAIN: string;
      /** Application Audience (AUD) tag of the Access application */
      ACCESS_AUD: string;
      SPACES: Record<string, SpaceConfig>;
    }
  }
}

export type Env = Cloudflare.Env;
