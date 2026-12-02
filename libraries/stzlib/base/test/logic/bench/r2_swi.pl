% stzlib-logic R2 -- one run of SWI-Prolog, with tabling, on one program of the set.
%   swipl r2_swi.pl <program.pl> <out file> <pred/arity> ...
% Consults the program (every derived predicate is declared `:- table` there), asks each derived predicate with every
% argument free, writes their facts sorted, one a line, to the out file, and prints one line:
%   RESULT|swi|<program>|<facts written>|-|<ns to the fixed point>|<table space bytes>|ok

:- initialization(main, main).

main :-
    current_prolog_flag(argv, [Program, Out | Specs]),
    consult(Program),
    findall(G, (member(Spec, Specs), spec_goal(Spec, G)), Goals),
    get_time(T0),
    % the fixed point: every table complete (answers are read after the clock stops)
    forall(member(G, Goals), ( call(G), fail ; true )),
    get_time(T1),
    findall(T, (member(G0, Goals), copy_term(G0, G), call(G), with_output_to(string(T), write_fact(current_output, G))), Texts0),
    % sorted as texts, by code point, as tier 1's side sorts them; LF line ends on every system
    sort(Texts0, Texts),
    length(Texts, N),
    setup_call_cleanup(open(Out, write, S, [newline(posix)]),
                       forall(member(T, Texts), format(S, "~s~n", [T])),
                       close(S)),
    Ns is round((T1 - T0) * 1.0e9),
    ( catch(statistics(table_space_used, Bytes), _, fail) -> true ; Bytes = -1 ),
    file_base_name(Program, Base),
    format("RESULT|swi|~w|~d|-|~d|~d|ok~n", [Base, N, Ns, Bytes]).

spec_goal(Spec, Goal) :-
    atom_string(Spec, S),
    split_string(S, "/", "", [P, A]),
    atom_string(Name, P),
    number_string(Arity, A),
    functor(Goal, Name, Arity).

% the same text tier 1 writes: name(a,b), no spaces
write_fact(S, F) :-
    F =.. [Name | Args],
    format(S, "~w(", [Name]),
    write_args(S, Args),
    format(S, ")", []).

write_args(_, []).
write_args(S, [A]) :- !, format(S, "~w", [A]).
write_args(S, [A | As]) :- format(S, "~w,", [A]), write_args(S, As).
