import { createHost as createScheduleHost } from './schedules-host.js';

export function createHost() {
  return createScheduleHost({ bound: true });
}
