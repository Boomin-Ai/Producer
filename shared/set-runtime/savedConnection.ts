import type {Connection as ProviderConnection} from '../../server/src/dataIntegrations/providers';
import type {SocialConnection} from './social';

export type Connection=ProviderConnection|SocialConnection;
export interface SavedConnection {connection:Connection;revision:number;hasSecret:boolean;status:'unverified'|'ready'|'error';error:string;testedAt:number|null}
