// Before anything draws itself for the first time: which language it is, and whose accounts there are.
import { speak } from '../world';
import { syncAccounts } from './accounts';

speak();
syncAccounts();
