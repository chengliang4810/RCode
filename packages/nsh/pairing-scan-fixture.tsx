import { mount, Text } from 'nsh';
import { parseDirectOrPairingScan, scanConnectingLabel } from './mobile-init-model';
import { encodePairingConnectionPayload } from './shared/lib/connectionPayload';

function PairingScanFixture() {
  const link = encodePairingConnectionPayload({
    v: 2, serverId: 'fixture-host', label: '测试主机', pairingId: 'fixture', secret: 'synthetic',
    candidates: [{ type: 'lan', url: 'http://192.168.1.2:3456' }],
  });
  const scan = parseDirectOrPairingScan(link);
  const duplicate = parseDirectOrPairingScan(link + '&p=extra');
  return <Text>{[typeof atob, typeof TextDecoder, typeof URL, scan.kind, scanConnectingLabel(scan), duplicate.kind].join('/')}</Text>;
}

mount(PairingScanFixture);
