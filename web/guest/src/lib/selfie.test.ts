import { fitWithin } from './selfie';

describe('fitWithin', () => {
  it('scales the long edge down to the limit', () => {
    expect(fitWithin(4000, 3000, 1280)).toEqual({ w: 1280, h: 960 });
    expect(fitWithin(3000, 4000, 1280)).toEqual({ w: 960, h: 1280 });
  });
  it('leaves small images alone', () => {
    expect(fitWithin(800, 600, 1280)).toEqual({ w: 800, h: 600 });
  });
});
