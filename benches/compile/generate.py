"""3軸を独立に変える、固定入力のSuzコンパイル計測用生成器。"""

AXES = ('functions', 'bindings', 'depth')


def generate(axis, size):
    if axis not in AXES or size < 1:
        raise ValueError('Expected functions, bindings or depth and a positive size')
    if axis == 'functions':
        # mainから全関数を直接呼ぶ。深さを増やさず関数数だけを変える。
        functions = '\n'.join(f'fn bench_fn_{i}(x: u32) -> u32 {{ return x +% {i + 1} }}' for i in range(size))
        calls = '\n'.join(f'v = bench_fn_{i}(v)' for i in range(size))
        return f'{functions}\nfn main() -> u8 {{\nvar v: u32 = 1\n{calls}\nlog info "${{v}}"\nreturn 0\n}}\n'
    if axis == 'bindings':
        bindings = '\n'.join(f'fix v{i + 1} = v{i} +% 1' for i in range(size))
        return f'fn main() -> u8 {{\nfix v0: u32 = 1\n{bindings}\nlog info "${{v{size}}}"\nreturn 0\n}}\n'
    # 戻り値をmainまで使い、到達不能関数だけを増やす入力にはしない。
    functions = ['fn bench_fn_0(x: u32) -> u32 { return x +% 1 }']
    functions.extend(f'fn bench_fn_{i}(x: u32) -> u32 {{ return bench_fn_{i - 1}(x) +% 1 }}' for i in range(1, size))
    return '\n'.join(functions) + f'\nfn main() -> u8 {{\nfix v = bench_fn_{size - 1}(1)\nlog info "${{v}}"\nreturn 0\n}}\n'
