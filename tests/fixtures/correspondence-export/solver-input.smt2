(set-logic QF_BV)
(declare-fun input_0 () (_ BitVec 64))
(assert (and true (not (and (=> (bvslt input_0 #x0000000000000000) (= (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 input_0) #x0000000000000000)) (=> (bvsge input_0 #x0000000000000000) (= (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 input_0) input_0))))))
(check-sat)
